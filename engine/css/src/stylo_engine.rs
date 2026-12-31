//! Stylo-backed [`StyleEngine`], compiled only under `--features stylo`.
//!
//! CLAUDE.md's reuse target for CSS is Stylo (Servo/Firefox's production engine).
//! Fully driving Stylo's cascade — building its `Device`, `Stylist`, author
//! `CascadeData`, and mapping its `ComputedValues` back onto [`crate::ComputedStyle`]
//! — is a substantial integration and is the follow-on work behind this boundary.
//!
//! For now this adapter *links* Stylo (proving the dependency builds and the
//! feature/trait wiring is correct) and delegates to [`MinimalCascade`] so behavior
//! is well-defined. Replacing the delegation body with a real Stylist run is a
//! change contained entirely to this file — no caller sees the difference.
//!
//! D2 Step-0 (see [`crate::stylo_probe`]) has already proven the *non-DOM half* of
//! that run works here — building a `Device`, parsing with Stylo's own parser, and
//! compiling selectors through a `Stylist`. The `selectors::Element` wall (30 methods)
//! is landed and tested (see [`crate::stylo_dom`]). What still blocks stopping the
//! delegation, confirmed against the on-disk `stylo-0.19.0` source:
//!
//! 1. **The `TElement` type requirement.** Both cascade entry points
//!    (`Stylist::compute_for_declarations` and `properties::cascade`) are
//!    `where E: TElement`, even though the element is passed `None` and no `TElement`
//!    method is called at runtime. Rust still requires *naming* a concrete `E`, so a
//!    type implementing `TElement` must exist — a closed graph of `TDocument` (5) +
//!    `TNode` (20) + `TShadowRoot` (6) + `TElement` (76) methods over the arena.
//! 2. **The `ComputedValues` → [`crate::ComputedStyle`] mapping** (~30 properties over
//!    Stylo's packed computed-value types). Independently testable against
//!    `Device::default_computed_values()` without (1).
//!
//! The **exact, source-verified, step-by-step plan** (signatures, module paths, the
//! `match → merge → compute_for_declarations → read` flow, and the property-mapping
//! table) lives in `docs/parity/STYLO-CASCADE-PLAN.md`. This adapter delegates to
//! [`MinimalCascade`] until that lands, so behaviour is well-defined meanwhile.

use euclid::{Scale, Size2D};
use selectors::context::{
    MatchingContext, MatchingForInvalidation, MatchingMode, NeedsSelectorFlags, SelectorCaches,
};
use selectors::matching::matches_selector;
use stylo::context::QuirksMode;
use stylo::device::servo::FontMetricsProvider;
use stylo::device::Device;
use stylo::font_metrics::FontMetrics;
use stylo::media_queries::{MediaList, MediaType};
use stylo::properties::declaration_block::parse_style_attribute;
use stylo::properties::style_structs::Font;
use stylo::properties::{
    ComputedValues, Importance, PropertyDeclaration, PropertyDeclarationBlock,
};
use stylo::queries::values::PrefersColorScheme;
use stylo::servo_arc::Arc as ServoArc;
use stylo::shared_lock::{SharedRwLock, SharedRwLockReadGuard, StylesheetGuards};
use stylo::stylesheets::container_rule::ContainerCondition;
use stylo::stylesheets::{
    AllowImportRules, CssRule, CssRuleType, CustomMediaEvaluator, DocumentStyleSheet, Namespaces,
    Origin, Stylesheet as StyloStylesheet, UrlExtraData,
};
use stylo::stylist::Stylist;
use stylo::values::computed::font::GenericFontFamily;
use stylo::values::computed::{CSSPixelLength, Length};

use manuk_dom::{Dom, NodeData, NodeId};

use crate::stylo_dom::{ElementDataStore, StyloElement};
use crate::stylo_map::to_computed_style;
use crate::var_depth::VarBound;
use crate::{MinimalCascade, StyleEngine, StyleMap, Stylesheet};

/// Stylo cascade adapter — a **real** [`StyleEngine`] backed by Stylo's cascade.
///
/// [`Self::cascade`] runs [`cascade_via_stylo`] (UA sheet + author sheets + inline
/// `style=`, matched with Stylo's selector engine, computed with
/// `compute_for_declarations`, mapped to [`ComputedStyle`]) at a default viewport. This is
/// what gives real `var()` / `@media` / spec-complete-selector / `font-family` styling.
/// [`MinimalCascade`] remains the crate default (no heavy build, hand-tuned to the parity
/// harness); Stylo is selected under `--features stylo` by callers that opt in.
#[derive(Debug, Default, Clone, Copy)]
pub struct StyloEngine;

impl StyleEngine for StyloEngine {
    fn cascade(&self, dom: &Dom, sheets: &[Stylesheet]) -> StyleMap {
        // The trait carries no viewport; use a standard one (only affects `@media` /
        // viewport-relative units). Callers with a real viewport use `cascade_via_stylo`.
        cascade_via_stylo(dom, sheets, 1024.0, 768.0)
    }
}

/// The font-metrics provider Stylo queries when resolving font-relative units.
///
/// The one metric it answers with a real number is **`zero_advance_measure`** — the advance
/// of the `0` glyph, which is the definition of the CSS `ch` unit. Left as
/// `FontMetrics::default()` (all `None`), Stylo falls back to the spec's `ch = 0.5em`
/// (`FontMetrics::zero_advance_measure_or_default`), so every `width: Nch` box came out
/// `N * 0.5em` while the text laid into it used the font's REAL advance (monospace `0` ≈
/// `0.6em`): the box was ~17% too narrow and monospace columns / `max-width: 65ch`
/// article measures overflowed. We resolve the family exactly as `layout::text_style` does
/// and measure `0` through the same shaper (`manuk_text::zero_advance_px`), so the metric and
/// the glyphs can never disagree. `x_height`/`cap_height`/`ic_width` stay `None` for now —
/// their spec fallbacks (`ex = 0.5em`, `cap = ascent`, `ic = 1em`) are unchanged, so `ex`
/// is a bounded follow-up and nothing regresses.
#[derive(Debug)]
struct StubFontMetrics;

impl FontMetricsProvider for StubFontMetrics {
    fn query_font_metrics(
        &self,
        _vertical: bool,
        font: &Font,
        base_size: CSSPixelLength,
        _flags: stylo::values::specified::font::QueryFontMetricsFlags,
    ) -> FontMetrics {
        // Family list, in author order, mapped to the plain names the text layer resolves —
        // the SAME extraction `stylo_map` uses when it maps `font-family` onto ComputedStyle.
        use stylo::values::computed::font::SingleFontFamily;
        let mut families: Vec<String> = Vec::new();
        for f in font.font_family.families.list.iter() {
            match f {
                SingleFontFamily::FamilyName(n) => families.push(n.name.to_string()),
                SingleFontFamily::Generic(g) => families.push(
                    match g {
                        GenericFontFamily::Serif => "serif",
                        GenericFontFamily::SansSerif => "sans-serif",
                        GenericFontFamily::Monospace => "monospace",
                        GenericFontFamily::Cursive => "cursive",
                        GenericFontFamily::Fantasy => "fantasy",
                        GenericFontFamily::SystemUi => "system-ui",
                        _ => "sans-serif",
                    }
                    .to_string(),
                ),
            }
        }
        // Bold/italic mirror `layout::text_style`'s FontKey so the resolved face matches.
        let bold = font.font_weight.value() >= 600.0;
        let italic = font.font_style != stylo::values::computed::font::FontStyle::NORMAL;
        let px = base_size.px();
        let zero = manuk_text::zero_advance_px(&families, bold, italic, px);
        // `ex`: the face's real x-height (OS/2 sxHeight), or `None` → Stylo keeps `ex = 0.5em`.
        let x_height = manuk_text::x_height_px(&families, bold, italic, px).map(Length::new);
        // `cap`: the face's real cap-height (OS/2 sCapHeight). Its fallback is `ascent`, which this
        // provider never set — so `cap` resolved to 0px and any `cap`-sized box COLLAPSED. Filling
        // it fixes that; `None` still leaves the (now equally-unset) ascent fallback for a face that
        // declares no cap-height.
        let cap_height = manuk_text::cap_height_px(&families, bold, italic, px).map(Length::new);

        FontMetrics {
            zero_advance_measure: Some(Length::new(zero)),
            x_height,
            cap_height,
            ..FontMetrics::default()
        }
    }
    /// ⚠⚠⚠ **THE MONOSPACE DEFAULT SIZE IS A PROPERTY OF THE COMPUTED FAMILY, NOT OF FIVE TAG
    /// NAMES — and this hook is the ONE place the rule belongs.**
    ///
    /// `font-size: medium` (the initial value) resolves against a **per-generic** base size: 16px
    /// for the variable-width default and **13px when the computed generic family is monospace**.
    /// That is why `<code>` famously renders smaller than the prose around it. Stylo calls exactly
    /// this hook from `specified::FontSize::to_computed_value`, so implementing it correctly makes
    /// the engine get the hard half — *"only when the size is still `medium`"* — for free.
    ///
    /// The rule was previously written as a UA **declaration**, `pre, code, kbd, samp, tt
    /// { font-size: 13px }`, and that is wrong in **both directions at once**. Chrome, asked to
    /// recite it rather than recalled:
    ///
    /// ```text
    ///                                                       Chrome        ours (UA declaration)
    ///   <code> in  body { font: 16px monospace }           16px  38.53      13px  31   TOO SMALL
    ///   <code> in  div  { font-size: 20px }                20px  48.17      13px  31   TOO SMALL
    ///   <code> at the default size                         13px  31.31      13px  31   control ✓
    ///   <span style="font-family:monospace"> at default    13px  31.31      16px  39   TOO BIG
    /// ```
    ///
    /// A UA declaration **beats inheritance** by construction, so it pinned every `<code>` and
    /// `<pre>` to 13px on the huge majority of the web that sets a body font-size — documentation,
    /// wikis, blogs, every site with a design system. And because it keys on the TAG, it missed the
    /// element that actually asks for monospace. The tag list was a *constant fitted at one point*:
    /// it agrees with Chrome on exactly the row where nobody has set a font size.
    ///
    /// ⚠ 13px, not 13.333px: that is the fixed-font default, measured off Chrome on this box
    /// (`getComputedStyle(code).fontSize === "13px"`), and it is a different constant from the
    /// 13.333px UA *form-control* font this project already carries.
    fn base_size_for_generic(&self, generic: GenericFontFamily) -> Length {
        match generic {
            GenericFontFamily::Monospace => Length::new(13.0),
            _ => Length::new(16.0),
        }
    }
}

/// **The quirks verdict, as Stylo's enum.** Read off the `Dom` every one of these call sites already
/// holds, so no signature has to carry it.
fn qm_of(dom: &Dom) -> QuirksMode {
    if dom.quirks() {
        QuirksMode::Quirks
    } else {
        QuirksMode::NoQuirks
    }
}

/// **Quirks mode matches id and class CASE-INSENSITIVELY**, so the index must be keyed the same way it
/// is queried or the bucket lookup filters candidates out *before* matching ever runs — a half-fix that
/// looks complete, because `MatchingContext` would be saying "case-insensitive" about rules the index
/// had already discarded. Applied at BOTH ends: here when bucketing, and in `candidates` when querying.
fn index_key(v: &str, qm: QuirksMode) -> String {
    if qm == QuirksMode::Quirks {
        v.to_ascii_lowercase()
    } else {
        v.to_string()
    }
}

fn make_device(width: f32, height: f32, quirks: QuirksMode) -> Device {
    Device::new(
        MediaType::screen(),
        quirks,
        Size2D::new(width, height),
        Size2D::new(width, height),
        Scale::new(1.0),
        Box::new(StubFontMetrics),
        ComputedValues::initial_values_with_font_override(Font::initial_values()),
        PrefersColorScheme::Light,
        Default::default(),
        Default::default(),
    )
}

/// A minimal user-agent stylesheet (CSS text, parsed by Stylo like any sheet). Prepended
/// to the author sheets so type selectors get the browser defaults (block/inline/table
/// display, heading sizes, list/table padding) — the Stylo-side analogue of the minimal
/// engine's `apply_ua_defaults`. Author rules win by specificity/order (UA selectors are
/// low-specificity type selectors, parsed first).
const UA_CSS: &str = r#"
html, body, div, section, article, header, footer, nav, main, aside, figure,
figcaption, address, p, blockquote, ul, ol, li, dd, dt, pre, hr, h1, h2, h3, h4, h5, h6,
form, fieldset, table, caption, center, menu, dl { display: block; }
/* ⚠⚠⚠ **`-moz-center`, NOT `center` — the two are different properties that share a name.** Written
   as `center` this rule INHERITS into every table cell inside a `<center>`, and Chrome's does not:
   a `<table>` resets the legacy `-webkit-*`/`-moz-*` keywords back to `start` (Stylo's own
   `adjust_for_table_text_align`, which is already compiled into our build and fires only on these
   keywords). `news.ycombinator.com` is the case — its whole page is a `<table>` inside a `<center>`,
   so every story title rendered centred in its cell at x=295 where Chrome left-aligns it at 129.
   The legacy keywords also align BLOCK children, which is what makes `<center>` centre a table at
   all; see `apply_legacy_block_align` below. */
center { text-align: -moz-center; }
/* ⚠⚠⚠ **THE `dir` ATTRIBUTE IS A CASCADE INPUT, AND THIS SHEET DID NOT HAVE IT.** `dir="rtl"` was
   implemented only in `MinimalCascade`'s presentational hints and then *recovered* onto the computed
   style after Stylo had already run (`cs.direction = m.direction`, below). That is enough for the
   things WE resolve from `direction` — inline reorder, `text-align: start/end` — and it is not enough
   for the one thing STYLO resolves from it: every **logical** property is mapped to a physical one
   inside `compute_for_declarations`, against Stylo's own `WritingMode`. With no `direction`
   declaration in any sheet that writing mode was LTR on every element of every page, so
   `margin-inline-start` on an RTL page resolved to `margin-LEFT`. Measured against Chrome, 28 rows,
   `direction` set two ways (`/tmp/bat-rtl2.html`):

     row                                   dir=rtl ATTRIBUTE            direction:rtl STYLESHEET
     margin-inline-start:25px            Chrome 275   ours 300  ✗       Chrome 275   ours 275  ✓
     margin-inline-end:25px              Chrome 300   ours 275  ✗       Chrome 300   ours 300  ✓
     inset-inline-start:25px (abs)       Chrome 275   ours  25  ✗       Chrome 275   ours 275  ✓
     margin-inline:25px 60px             Chrome 275   ours 240  ✗       Chrome 275   ours 275  ✓

   **The stylesheet column is already perfect**, which is what makes the attribute column a missing
   UA rule and not a missing feature — Stylo's logical resolution works, it was never told the
   direction. And the attribute is not the rare spelling: `<html dir="rtl">` is how essentially every
   Arabic/Hebrew/Persian/Urdu site declares itself, so the whole family was wrong on exactly the
   pages that use it.

   UA origin, so an author's own `direction` still wins (`dir="rtl" style="direction:ltr"` reads LTR,
   and a `dir="ltr"` child undoes an RTL parent — both are rows in `G_DIR_ATTR_LOGICAL`, and each
   rule is RED-proven by a different one). ⚠ The ` i` flag is **documentation, not behaviour**: the
   gate stays green without it, because `dir` is on HTML's list of attributes whose values selectors
   match ASCII-case-insensitively and Stylo implements the list. Measured rather than assumed — a
   non-listed attribute is still case-SENSITIVE here (`[data-x="abc"]` does not match `data-x="ABC"`,
   Chrome agreeing), so this is HTML's rule firing and not a blanket insensitivity of ours. */
[dir="ltr" i] { direction: ltr; }
[dir="rtl" i] { direction: rtl; }
/* The elements that are never rendered. Ours was missing the *media* half of the list, and
   `<source>` is the one that matters: `<picture><source>` is how the entire modern web serves
   responsive images, and every one of them was getting a real box with real height. Wikipedia alone
   invented 152px out of eight of them, in the middle of the article. Same shape as the `<script>`
   that painted its own source code down rust-lang.org — a metadata element with no `display:none`
   becomes content. Mirrors Chrome's html.css. */
head, title, meta, link, script, style, base, template,
param, datalist, basefont, noembed, noframes, rp { display: none; }
/* ⚠⚠ **`source`, `track`, `area` and `noscript` ARE NOT `display: none` — Chrome computes `inline`
   for all four** (measured with `getComputedStyle`, not recalled; `param`/`datalist`/`template`/`rp`
   really are `none` and stay above). They generate no box because their PARENT consumes them —
   `<picture>`/`<video>` render their `<img>`/media, `<map>` is not a container, `<noscript>` with
   scripting enabled holds raw text — which is a STRUCTURAL fact, not a stylesheet one. Hiding them
   here produced the right box and the wrong answer, and `getComputedStyle(source).display` is exactly
   what a responsive-image shim reads. The structural rule now lives in `layout::never_rendered`,
   where an author's `source { display: block }` cannot override it either. */
/* Form controls are **atomic inline boxes**, not inline elements with children. Left as plain
   `inline`, the inline collector recurses into a `<select>`'s `<option>`s and paints every one of
   them into the surrounding line — rust-lang.org's language picker rendered as a row of twelve
   language names instead of a dropdown. A control shows ITS OWN text (the selected option, the
   value, the placeholder); its children are its data, not its content. */
input, select, textarea, button, meter, progress { display: inline-block; }
/**** THIS LINE USED TO READ `display: none`, AND THE COMMENT ABOVE ALREADY SAID WHY THAT WAS WRONG.
   The `<source>`/`<picture>` note one paragraph earlier records the same lesson: hiding a
   structurally-unrendered element HERE produces the right box and the wrong answer, because
   `getComputedStyle` is what a page reads. An `<option>` is not hidden by a stylesheet; a `<select>`
   draws its own text instead of its children (`control_text`), which is a STRUCTURAL fact.
   Chrome computes `block`, and so does the MinimalCascade -- this sheet was the odd one out, which
   is exactly the divergence the `apply_ua_defaults` lockstep note warns about.
   Measured with the rule gone: the select is still 19px and the following paragraph still 54px
   down, both Chrome-exact, so nothing paints the options into the line. What changes is that the
   accessibility tree can finally see them -- under `display: none` a collapsed `<select>` exposed
   NO options at all, which is every dropdown on the web missing from an agent's perception. */
option, optgroup { display: block; }
/* Form controls are WIDGETS: a browser draws them, the page does not. Without a border, a
   background and an intrinsic size, a checkbox is nothing at all — every form on the web rendered
   its labels next to empty space. (These are UA rules, lowest specificity: any author styling
   still wins.) */
/* **A FORM CONTROL DOES NOT INHERIT THE PAGE'S FONT.** Chrome's `html.css` gives every control
   `font: -webkit-small-control`, which resolves to the ~13.3px system UI face — NOT the 16px the
   document is using. Inheriting it here made every control ~20% too big in both axes, and since a
   text field's intrinsic width is measured in characters, the error came straight back out as a
   wrong BOX width on every form on the web. Authors who want inheritance ask for it (`input {
   font: inherit }` is in most CSS resets) and this is UA-origin, so they still win. */
/* ⚠⚠ **`line-height` IS THE THIRD PROPERTY OF THAT SHORTHAND, AND LEAVING IT OUT LET THE PAGE'S OWN
   LINE-HEIGHT BACK IN.** `font: -webkit-small-control` is a SHORTHAND, so it resets `line-height` to
   `normal` — and a UA *declared* value beats inheritance, whatever the author put on `<body>`. We set
   only the family and the size, so `body { line-height: 1.7 }` — the single most common typographic
   rule on the modern web — inherited straight into every control and multiplied its height. A
   `<textarea rows=5>` at 16px measured 5 × 27.2 + 2 = **138** against Chrome's 5 × 19 + 2 = **97**,
   and a text field 29 against 20. Because a textarea's height is rows × line-height, the error is
   proportional to the control and lands on every form on the web that styles its body text.
   ⚠ Still UA-origin, so an author's OWN `line-height` on the control wins — asserted in the gate
   (`line-height:2` on a textarea is 98 in both engines, before and after). */
/* ── **`iframe { border: 2px inset }` — CHROME'S UA SHEET, AND WE HAD NO RULE AT ALL** (t1037).
   Asked of Chrome directly rather than recalled (`getComputedStyle` over every HTML element, surface
   audit #43): `<iframe>` is the ONLY replaced element carrying a UA border, and without it every
   unstyled iframe is 4px small on BOTH axes — `304x154` in Chrome against our `300x150` — on the
   29.2% of the corpus that ships one.

   ⚠⚠⚠ **THE SECOND RULE IS NOT OPTIONAL AND THE FIRST MUST NOT LAND WITHOUT IT.** 10 of those 50
   corpus sites write `frameborder="0"`, and they were passing BY ACCIDENT — we matched Chrome there
   because we had no border to remove. Adding the border alone would REGRESS every one of them, which
   is the exact shape of a fix that trades one class of the web for another.

   ⚠⚠ **`border-width: 0`, NOT `border: none`, and Chrome's own numbers are why.** Measured:

     <iframe>                     border = 2px inset   304x154
     <iframe frameborder="0">     border = 0px INSET   300x150   <- the STYLE survives
     <iframe frameborder="1">     border = 2px inset   304x154
     <iframe frameborder="no">    border = 0px inset   300x150

   The style stays `inset` and only the width goes to zero — the signature of a hint on
   `border-width`. `border: none` would compute the style away too and disagree with Chrome on a
   property a page can read back. Written as a UA attribute selector rather than a presentational
   hint deliberately: t1026 recorded that our hint block is prepended BELOW the UA sheet, so a hint
   would LOSE to the rule above it. Same origin, higher specificity, no cascade surgery. */
/* ── **`small` / `big` — the relative font-size keywords, and `<small>` is 8.8% of the corpus**
   (t1038, from surface audit #43's UA-sheet enumeration). We had no rule for either, so a legal
   line, a caption, a byline and a footnote all rendered at the PARENT's size — the wrong height and
   the wrong width, on every one of them.

   Chrome-measured (`getComputedStyle`, not recalled), and the nesting row is what shows it is a
   RATIO and not a constant:

     parent 16px   <small> 13.3333px    <big> 19.2px
     parent 16px   <small><small> 11.1111px      <- 13.3333 / 1.2, so it compounds
     parent 10px   <small>  8.33333px
     parent 32px   <small> 26.6667px

   i.e. exactly the CSS relative-size step of 1.2 in this range. */
/* ── **THE REST OF surface audit #43's UA-SHEET ENUMERATION** (t1038). Each value is Chrome's own,
   read back with `getComputedStyle` over every HTML element, and each has its own probe row in
   `tests/wpt/corpus/ua-defaults.html`. They are ONE mechanism — a missing UA declaration — and each
   was invisible until the reference was asked to recite its own sheet.
   ⚠ `<ruby>` is deliberately ABSENT: Chrome computes `display: ruby`, which is a layout mode this
   engine does not implement, and writing the declaration would claim a capability the layout cannot
   honour. Named here rather than left looking overlooked. */
/* ⚠⚠ **`audio` UNQUALIFIED HID THE ONE `<audio>` THAT RENDERS.** Chrome's sheet is
   `audio:not([controls])`, and it matters: a bare `<audio>` is `display: none` at 0x0, but
   `<audio controls>` is `inline` at **300x54** — the control bar, which is the only form of the
   element a user ever sees. Found by `both_ua_sheets_agree_on_which_elements_are_display_none` on
   its first run, as a drift against `apply_ua_defaults` (which said `inline` for both and so was
   wrong the other way). */
audio:not([controls]) { display: none; }
hgroup, search { display: block; }
nobr { white-space: nowrap; }
/* ⚠⚠⚠ `<legend>` IS DELIBERATELY ABSENT, AND IT COST TWO ATTEMPTS TO EARN THAT.
   Audit #43's enumeration reported `display=block paddingLeft=2px paddingRight=2px`.
   · Applying `display: block` literally made ours FILL the fieldset — **400x20 against Chrome's
     29x20**, a 371px regression measured on the very battery that proposed it. A legend inside a
     `<fieldset>` is a special box that shrinks to fit whatever its computed `display` says.
   · The 2px padding alone was then **INERT**: the box stayed 29x19 and the residual 2px of `x` did
     not move, because Chrome's legend sits at `x=2` from the **FIELDSET's border**, not from any
     padding of its own. A rule that changes nothing is worse than no rule — it reads as coverage.
   **An enumerated computed value is a FACT about the reference, not always a RULE you can copy**:
   the value may be produced by machinery the declaration does not carry. The residual is a fieldset
   question worth 0.6% of the corpus, and it is named here rather than papered over. */

small { font-size: smaller; }
big { font-size: larger; }

iframe { border: 2px inset; }
iframe[frameborder="0"], iframe[frameborder="no"] { border-width: 0; }

input, select, textarea, button {
  font-family: Arial, sans-serif;
  font-size: 13.333px;
  line-height: normal;
}
input, textarea, select {
  border: 1px solid #767676;
  background-color: #ffffff;
  padding: 1px 2px;
  color: #000000;
}
/* ⚠⚠⚠ **A TEXT FIELD'S UA BORDER IS 2px, AND t1038 MEASURED THAT AND DECLINED IT — CORRECTLY, FOR
   THE REASON IT GAVE, AND THE REASON HAS A SECOND HALF.** That tick found Chrome computes
   `2px inset` here and that ours were 2px short in HEIGHT (19 against 21) — but it also found the
   default WIDTH was already exactly Chrome's 205, and refused to trade an exact width for a
   corrected height. **What it did not do is re-derive the intrinsic-width intercept against the
   corrected border**, and once that is done there is no trade: the four `size=` rows it measured
   stay exact and the height becomes right. Chrome, border box, control font:

     size=      1      5     20     40         font-size: 20px, size=20 → 303   size=5 → 123
     Chrome    53     85    205    365
     before    53     85    205    365   ← exact, on 1px border + intercept 2.925
     after     53     85    205    365   ← exact, on 2px border + intercept 2.75

   The old pair was exact **only at the UA font size**, because `2.925·fs + 6` and `2.75·fs + 8`
   cross at fs ≈ 13.3 and nowhere else — at `font-size: 20px` the old model gave 305 against
   Chrome's 303. **Two wrong constants that agree at one point read as a calibrated formula**, and
   the point they agree at is the only one anybody had measured. The height was 2px short at every
   size, on 51.5% of the burndown corpus.

   ⚠ `input[type=file]` is excluded and stays 1px: Chrome gives it `border: 0; padding: 0` and ours
   gives it this sheet's border and a button-like padding, so it is wrong in a way this rule does
   not address — widening it would be a bigger error, not a smaller one. 0 of 171 corpus pages.
   ⚠ `inset` vs our `solid` is the bevel, i.e. paint; the box is what the siblings lay out against. */
input:not([type=checkbox]):not([type=radio]):not([type=file]) { border-width: 2px; }
/* ⚠⚠⚠ **A CHECKBOX IS `border-box`, AND IT IS THE ONE CONTROL WHOSE BORDER WE DRAW AND CHROME DOES
   NOT.** Chrome computes `width: 13px; height: 13px; box-sizing: border-box; border: 0` and paints
   the box natively (`appearance: auto`); we have no native control painter, so the 1px border above
   IS our checkbox — which under `content-box` made every checkbox and radio on the web **15x15
   against Chrome's 13x13**, and an author's own `width: 30px` came out 32. `border-box` keeps the
   border we need to draw and hands back Chrome's outer box.

   **And they carry a MARGIN, which is the half that moves the text beside them.** Chrome:
   `checkbox 3px 3px 3px 4px` · `radio 3px 3px 0 5px` — asymmetric, per-type, and ours were zero, so
   every "☐ Remember me" label sat 4px left and 3px high of where Chrome puts it. Measured on
   `xx<input type=checkbox>xx<input type=radio>xx`: Chrome puts the radio at x=63.53, which is the
   checkbox's own margins and the radio's 5px left margin summed — a row of controls accumulates
   this, so it is a `dx` error that grows along the line rather than a constant offset. */
input[type=checkbox], input[type=radio] {
  padding: 0;
  box-sizing: border-box;
  margin: 3px 3px 3px 4px;
  background-color: #ffffff;
}
/* `:checked` now matches (it did not, until this tick) — so a ticked box can finally LOOK ticked. */
input[type=checkbox]:checked, input[type=radio]:checked { background-color: #1a73e8; }
input[type=radio] { border-radius: 7px; margin: 3px 3px 0 5px; }
/* **A `<textarea>`'s padding is `2px` ON ALL FOUR SIDES — the `1px 2px` above is the TEXT FIELD's.**
   Chrome, asked to recite it (`getComputedStyle`), answers `2px` for textarea and `1px 2px` for
   input; the shared rule gave both the input's. It was invisible on every intrinsic row because the
   `rows` height formula below carried a `+ 2.0` addend measured to absorb exactly this — the fudge
   and the missing padding cancelled, and only an AUTHOR-SPECIFIED height could show it:
   `<textarea style="width:100px;height:40px;border:0">` is **104x44** in Chrome and was 104x42 here.
   The addend is deleted in the same edit; a cancelling pair has to move together or one of the two
   rows goes red. */
textarea { padding: 2px; }
/* ⚠⚠ **A BUTTON'S UA BORDER IS 2px, NOT 1px, AND IT IS 2px ON ALL FOUR SIDES OF THE COMMONEST
   ELEMENT ON THE WEB.** Chrome's UA sheet computes `border: 2px outset` here (read back through
   `getComputedStyle`, not guessed); we declared 1px, so every button on every page was **2px short
   in BOTH axes**. Measured on an unstyled fixture, 13.333px UA font:

     <button>Search</button>          Chrome 58.2 x 21    before 56 x 19    after 58 x 21
     <input type=button value=Go>     Chrome 33.8 x 21    before 32 x 19    after 34 x 21

   `<button>` is on **55.6% of the burndown corpus** (`docs/loop/CORPUS-CONSTRUCTS.md`) — the single
   most common construct measured — so this is one declaration against more of the corpus than any
   other number left standing.

   ⚠ **TEXT INPUTS ARE DELIBERATELY NOT CHANGED, and the reason is a measurement.** Chrome gives them
   `2px inset` too and ours are likewise 2px short in HEIGHT (19 against 21) — but their WIDTH is
   already **exactly** Chrome's 205, because a text field's intrinsic width is a `size`-driven
   formula with its own intercept. Widening the border without retuning that formula would trade an
   exact width for a corrected height, which is a trade, not a fix. Named, measured, not taken.

   ⚠ `outset` vs our `solid` is a PAINT difference (the bevel), not a geometry one; the box is what
   every sibling is laid out against, so the width lands first. */
input[type=submit], input[type=reset], input[type=button], button {
  background-color: #efefef;
  border: 2px solid #767676;
  padding: 1px 6px;
  text-align: center;
}
/* **BUTTONS AND `<select>` ARE `border-box`; TEXT FIELDS AND `<textarea>` ARE NOT.** Chrome's UA
   sheet draws that line and it is not intuitive — the controls that look most alike are on opposite
   sides of it. Measured at `height:50px; padding-top:20px`, used border-box height:

     button  submit  text  select  textarea  div
       50      50     70     50       70      70     Chrome
       70      70     70     70       70      70     us, before this rule

   So a button, a submit input and a select were **too tall by exactly their vertical padding plus
   borders** on every page that sets a height and padding on them — which is what every design system
   does to a button. It also blocked the button-centring rule landed at t850: that divides the slack
   in the CONTENT box, so it cannot be right until the content box is.
   ⚠ UA-origin, so an author's own `box-sizing` still wins — asserted in the gate. */
input[type=submit], input[type=reset], input[type=button], button, select {
  box-sizing: border-box;
}
input[type=hidden] { display: none; }
/* `hidden` global attribute — https://html.spec.whatwg.org/#hidden-elements. An element carrying the
   boolean `hidden` attribute is NOT rendered. This is one of the most common visibility toggles on
   the whole web: feature-detect fallbacks, tab panels, initial-collapsed accordions, `el.hidden =
   false` show/hide. Without this rule `<div hidden>` reported `display:block` and painted its
   contents into the page (measured — the plain global attribute was never in the sheet; only the
   `input[type=hidden]` value was). The `:not([hidden="until-found"])` exception matches the spec:
   `until-found` is rendered with `content-visibility: hidden` (findable-but-collapsed), which we do
   not yet support — so we leave it visible rather than falsely collapse content we cannot later
   reveal on find. Keep in lockstep with `apply_ua_defaults` in css/src/lib.rs. */
[hidden]:not([hidden="until-found"]) { display: none; }
/* `<dialog>` — a CLOSED dialog is not rendered. Without this rule a dialog is just a block, so
   every modal's contents (the confirm-delete copy, the cookie-consent form, the command palette)
   were painted into the middle of the page before anyone opened it. Chrome's html.css has the same
   pair: hidden until `open`, then a centered auto-margin box. Keep in lockstep with
   `apply_ua_defaults` in css/src/lib.rs — the two cascades disagreeing about whether a modal
   renders is exactly the `<source>` bug again. */
/* `<details>` — a CLOSED disclosure renders ONLY its summary. Without this every collapsible on
   GitHub (every "Show diff", every folded review comment), MDN and every docs site rendered
   permanently expanded, which is not a cosmetic difference: a page of collapsed sections becomes a
   wall of everything at once, and the summary loses any meaning. Same lockstep requirement as
   `<dialog>` below — `apply_ua_defaults` + `cascade_node` in css/src/lib.rs must agree, or the two
   cascades disagree about whether a section renders.
   `!important`, because Chrome hides a closed section's body in the `::details-content` slot, so an
   author's `.menu { display: flex }` on a child cannot reveal it. Without it office.com's closed nav
   menus painted over the whole first screen (FL.H1.10). Known limit: this merge does not rank UA
   important above author important, so an author's own `!important` display still reveals it. */
summary { display: block; }
details:not([open]) > *:not(summary) { display: none !important; }
dialog { display: none; }
dialog[open] {
  display: block;
  margin: auto;
  border: 2px solid #767676;
  background-color: #ffffff;
  color: #000000;
  padding: 1em;
}
/* `[popover]` — the same rule shape as `<dialog>`, for the same reason: a popover (menu, tooltip,
   dropdown, toast) is hidden until shown, and without this its contents render inline in the middle
   of the page. `popover` is a GLOBAL attribute, so this is keyed on the attribute, not a tag.
   `data-manuk-popover-open` is what `showPopover()` sets — the `:popover-open` state, in a form the
   Rust top-layer stacking can also read. */
[popover] { display: none; }
[popover][data-manuk-popover-open] {
  display: block;
  border: 1px solid #767676;
  background-color: #ffffff;
  color: #000000;
  padding: 0.25em;
}
/* ── Vertical block metrics. Measured out of real Chrome (`createElement` + `getComputedStyle`),
   not recalled from the spec. This sheet had `p`/`blockquote`/`h1-h6` and NOTHING else, while
   `apply_ua_defaults` in css/src/lib.rs — the OTHER cascade — already carried `ul`/`ol` at 1em and
   `body` at 8px. The two had drifted apart on the property that decides where everything below a
   list lands, and since Stylo is the live path for every real page, the live path was the wrong one.
   The FID-SWEEP's near-miss population (mdx=0, mdy=12..82, growing with content density) is this. */
body { margin: 8px; }
p { margin: 1em 0; }
/* Chrome indents a blockquote 40px on BOTH sides. `margin: 1em 0` does not merely omit that, it
   explicitly ZEROES it — a quote sat flush with the body text it is quoted from. */
blockquote, figure { margin: 1em 40px; }
ul, ol, menu { margin: 1em 0; }
/* A NESTED list gets NO vertical margin. Chrome's html.css says so, and it is the rule a
   from-memory implementation always misses: giving every list 1em unconditionally fixes the
   top-level case and newly over-spaces every nested menu, sidebar and table of contents on the
   web — which is precisely the shape (Wikipedia's `#p-tb` → `#n-randompage`, dy=-61) that sent
   us looking here. */
ul ul, ul ol, ol ul, ol ol, menu menu, ul menu, menu ul, ol menu, menu ol {
  margin-top: 0; margin-bottom: 0;
}
dl { margin: 1em 0; }
/* `dd` is indented from its `dt`, and `dt` is NOT — the pair is the whole visual grammar of a
   definition list. Indent both and it collapses back to a flat run of alternating lines. */
dd { margin-left: 40px; }
/* 1em of `pre`'s OWN 13px monospace font, so 13px — not 16px. */
pre { margin: 1em 0; }
hr { margin: 0.5em 0; }
h1 { font-size: 2em; font-weight: bold; margin: 0.67em 0; }
h2 { font-size: 1.5em; font-weight: bold; margin: 0.75em 0; }
h3 { font-size: 1.17em; font-weight: bold; margin: 0.83em 0; }
h4 { font-weight: bold; margin: 1.12em 0; }
h5 { font-size: 0.83em; font-weight: bold; margin: 1.5em 0; }
h6 { font-size: 0.75em; font-weight: bold; margin: 1.67em 0; }
b, strong, th { font-weight: bold; }
ul, ol { padding-left: 40px; }
/* Chrome's UA sheet underlines links and puts a marker on list items. Ours did neither, so every
   link on the web was bare text and every list was an indent. */
a:link, a:visited { text-decoration: underline; }
ul { list-style-type: disc; }
ol { list-style-type: decimal; }
u, ins { text-decoration: underline; }
/* ⚠ **Chrome's UA sheet raises/lowers these AND shrinks them, and ours did neither (t914).** With no
   rule at all a `<sup>` was ordinary inline text on the baseline at full size — so a footnote marker,
   a citation, a ™, an ordinal and every chemical formula on the web rendered as plain text in the
   middle of the line. `smaller` is the keyword Chrome uses, not a fixed size. */
sup { vertical-align: super; font-size: smaller; }
sub { vertical-align: sub; font-size: smaller; }
s, del, strike { text-decoration: line-through; }
abbr[title] { text-decoration: underline; }
/* ⚠ **`border-spacing: 2px` IS IN CHROME'S UA SHEET AND WAS MISSING FROM OURS (t908).** The
   separated-borders model insets every cell from the table edge and from its neighbours by this
   much, so a DEFAULT `<table>` — no author CSS at all, which is most of the data tables on the web
   — had every cell 4px too wide, flush against the table edge, and the table itself 4px too short
   per row. Chrome-measured, a 200px table with one `padding:0` cell: `<td>` at x=2 w=196 and the
   table 28 tall; ours was x=0 w=200 and 24. The property was already parsed, applied and
   Chrome-exact when an author SET it (`border-spacing:10px` matched to the pixel) — only the
   default was absent, which is why nothing caught it. */
table { display: table; border-spacing: 2px; }
tbody { display: table-row-group; }
/* ⚠ `thead`/`tfoot` are NOT `table-row-group`, and folding them in was the whole defect: CSS Tables
   lays row groups out header -> body -> footer regardless of source order, so a `<tfoot>` written
   before its `<tbody>` — the classic HTML4 idiom, still everywhere in legacy markup — rendered at
   the TOP of the table. The UA sheet is where Chrome makes the distinction and it is where we lost
   it. */
thead { display: table-header-group; }
tfoot { display: table-footer-group; }
/* ⚠⚠⚠ **CHROME'S `vertical-align` RULES FOR TABLES ARE DELIBERATELY *NOT* HERE (t1366).** Blink's
   UA sheet carries `thead, tbody, tfoot { vertical-align: middle }` and
   `tr, td, th { vertical-align: inherit }`, and a default `<td>` therefore CENTRES its content.
   Writing them in this sheet would be INERT: `vertical-align` is one of the properties the recovery
   block below (~line 1219) takes from MinimalCascade wholesale, because stylo 0.19 exposes no
   computed longhand for it — so whatever Stylo computes here is overwritten. The rule lives in
   `cascade_node` (css/src/lib.rs), which is also the only place with the PARENT that `inherit`
   needs. This comment is the lockstep: do not "restore" the missing declarations here. */
tr { display: table-row; }
td, th { display: table-cell; padding: 1px; }
caption { display: table-caption; }
/* ⚠⚠⚠ **`col`/`colgroup` HAD NO RULE HERE AT ALL, SO ON THE SHIPPING CASCADE THEY COMPUTED
   `inline`** — while `MinimalCascade`'s own UA table (`ua_defaults`) has had both since it was
   written. The same fix in `auto_col_widths` therefore came out Chrome-exact under the in-crate
   cascade (240/160) and completely inert under Stylo (200/200), because layout matches on
   `Display::TableColumn` and the element never had it. Two cascades, one stale.
   It is also a `getComputedStyle` divergence in its own right: Chrome reports `table-column`. */
colgroup { display: table-column-group; }
col { display: table-column; }
/* `pre` preserves whitespace. Chrome's UA sheet says so; ours did not, so every code block on
   the web folded its newlines into spaces and rendered as one endless line. */
/* ⚠⚠⚠ `pre, code, kbd, samp, tt { font-size: 13px }` LIVED HERE AND WAS WRONG IN BOTH DIRECTIONS.
   The rule the comment described — "`font-size: medium` resolves against the monospace default when
   the family is monospace" — is a property of the computed FAMILY, and writing it as a UA
   DECLARATION on five tags says something different: a declaration beats inheritance, so it pinned
   every `<code>` to 13px on the majority of the web that sets a body font-size (Chrome gives 20px
   inside `font-size:20px`; we gave 13px), while `<span style="font-family:monospace">` — the
   element that actually asks for monospace — got 16px where Chrome gives 13px. It agreed with
   Chrome on exactly one row: the one where nobody has set a font size.
   It now lives in `StubFontMetrics::base_size_for_generic`, the hook Stylo calls from
   `font-size: medium`'s own computation, which is also the only place that knows whether the size
   is still `medium`. See that function for the four measured rows. */
pre { font-family: monospace; white-space: pre; }
textarea { white-space: pre-wrap; }
code, kbd, samp { font-family: monospace; }
"#;

// ═══════════════════════════════════════════════════════════════════════════════════════════════
// PERF.1.2.b — INCREMENTAL RESTYLE.
//
// A script round on Wikipedia mutates a few hundred nodes and used to re-run the whole per-node walk
// (Stylo match + `to_computed_style` + pseudo + MinimalCascade) over all ~19k: 250-400 ms each.
//
// The walk is the only expensive part and it is a pure function of, per node: its own element data
// (tag, attributes, hover/focus/active state), its ANCESTORS' (descendant combinators, inheritance,
// `:lang`, presentational hints from a `<table>`), its SIBLINGS' (only for sheets that use sibling
// combinators / structural pseudo-classes), plus the sheets and the viewport. So the previous pass's
// per-node results are reused for every node outside the subtrees of the nodes whose fingerprint
// moved, and everything that runs over the WHOLE map afterwards (`finish_passes`: `:has()`, property
// recovery, effective opacity, legacy alignment) is re-run in full on a copy, by the SAME function
// the full cascade calls, so those cannot drift.
//
// ⚠ The fingerprint is computed from the `Dom` itself, not read off the dirty bits: the bits are
// cleared by other consumers (incremental layout) and a mutator that forgot `mark_dirty` would be an
// invisible stale style. A fingerprint cannot be forgotten.
//
// Whenever the reuse argument does not hold the answer is "do the full cascade": shadow DOM, a
// transition or animation in flight, `<html>` itself changed (root font size feeds every `rem`),
// the sheets/viewport changed, or more than a third of the document moved.
// `MANUK_FULL_RESTYLE=1` turns the whole thing off (the A/B arm); `MANUK_INCR_VERIFY=1` runs both and
// counts disagreements.
// ═══════════════════════════════════════════════════════════════════════════════════════════════

struct IncrCache {
    html: Vec<(String, String)>,
    base: u64,
    sheets: Vec<Stylesheet>,
    sib: u8,
    empty: bool,
    fp: crate::incr::FpTable,
    /// USABLE.1.b…b.a.a: [`crate::incr::SibKeys::left_relevance`] of this pass (signature, masks).
    lrel: Option<(u64, crate::incr::FpMap)>,
    /// The style map right after the walk, BEFORE `finish_passes` — what the next pass reuses.
    walk: StyleMap,
    minimal: StyleMap,
    cvs: std::collections::HashMap<NodeId, ServoArc<ComputedValues>>,
    /// Elements whose style depends on the animation clock: re-walked (with their subtrees) every pass.
    volatile: Vec<NodeId>,
    /// The sized `@container` re-pass: the laid-out sizes this pass answered its queries with.
    cq: std::collections::HashMap<NodeId, (f32, f32)>,
    /// What property recovery did last pass (see [`RecMap`]).
    rec: RecMap,
    /// What `fold_effective_opacity` did last pass (see [`FoldMemo`]).
    fold: FoldMemo,
    /// Which `:has()` rules matched which node last pass (see `RelativeIndex::memo_fingerprint`).
    has: Option<std::sync::Arc<crate::HasMemo>>,
    /// The `transition::PREV` generation this pass published, and the nodes it published an override
    /// for (a transition's before-change style) — what the next pass needs to publish only a delta.
    prev_gen: u64,
    prev_over: Vec<NodeId>,
    /// The nodes the shadow-content fill added last pass (see `finish_passes`), and the document's
    /// shadow-root count then.
    fill: (Vec<NodeId>, u32),
}

/// USABLE.1.b.a.a.a.a.a.b — keep at most [`crate::incr::INCR_SLOTS`] caches, newest first. The slots are
/// per thread, not per document, and a page runs tiny documents through the same cascade (apnews: 4-43
/// node `<iframe>` pages at 300x150 / 300x600, each a different viewport so never reusable by the main
/// document): every one of them pushed the 26k-node main document's cache out, and its next pass was a
/// whole non-incremental cascade (4-5 per load, 16-20 s). Over capacity, the smallest cache goes (the
/// older of equals) when it is at least [`SMALL_DOC_RATIO`] times smaller than the largest; else the oldest.
fn evict_slots(slots: &mut Vec<IncrCache>) {
    const SMALL_DOC_RATIO: usize = 8;
    while slots.len() > crate::incr::INCR_SLOTS {
        let big = slots.iter().map(|c| c.fp.len()).max().unwrap_or(0);
        let (small_i, small) = slots
            .iter()
            .enumerate()
            .rev()
            .min_by_key(|(_, c)| c.fp.len())
            .map(|(i, c)| (i, c.fp.len()))
            .unwrap();
        let victim = if small * SMALL_DOC_RATIO <= big {
            small_i
        } else {
            slots.len() - 1
        };
        slots.remove(victim);
    }
}

type SheetCache = Option<(u64, SharedRwLock, Vec<ServoArc<StyloStylesheet>>)>;
// USABLE.1.b…b.a.a.a.a.b.a.b.b: the RuleIndex/PseudoIndex built from the cached sheets, kept with the sheet key and
// the viewport (media queries read it). MANUK_NO_INDEX_CACHE=1 bypasses it (the gate's red mutant).
type IndexCache = Option<(
    u64,
    u64,
    u64,
    std::rc::Rc<RuleIndex>,
    std::rc::Rc<PseudoIndex>,
)>;
thread_local! {
    static INDEX_CACHE: std::cell::RefCell<IndexCache> = const { std::cell::RefCell::new(None) };
}
thread_local! {
    static SHEET_CACHE: std::cell::RefCell<SheetCache> = const { std::cell::RefCell::new(None) };
}
thread_local! {
    static INCR: std::cell::RefCell<Vec<IncrCache>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The sized `@container` re-pass keeps its own slots: it matches rules the unsized pass holds off,
    /// so neither pass may reuse the other's styles.
    static INCR_SIZED: std::cell::RefCell<Vec<IncrCache>> = const { std::cell::RefCell::new(Vec::new()) };
    static FORCE_FULL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {
    /// The query containers of the last sized pass: `(node, both axes queryable)`.
    static CONTAINERS: std::cell::RefCell<Vec<(NodeId, bool)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The rules inside `sheets`' `@container` blocks as a plain sheet. The incremental planner's matcher
/// (`MinimalCascade`) skips those blocks, so for the sized pass — where the rules are live — it has to
/// be shown them: for sibling/structural selectors and for what an `<html>` class flip reaches.
fn container_rule_bodies(sheets: &[Stylesheet]) -> Option<Stylesheet> {
    let mut bodies = String::new();
    for sheet in sheets {
        let src = sheet.source();
        let mut from = 0;
        while let Some(at) = src[from..].find("@container") {
            let Some(open) = src[from + at..].find('{') else {
                break;
            };
            let body = from + at + open + 1;
            let mut depth = 1u32;
            let end = src[body..]
                .char_indices()
                .find(|&(_, c)| {
                    depth += (c == '{') as u32;
                    depth -= (c == '}') as u32;
                    depth == 0
                })
                .map_or(src.len(), |(i, _)| body + i);
            bodies.push_str(&src[body..end]);
            bodies.push('\n');
            from = end;
        }
    }
    (!bodies.is_empty()).then(|| Stylesheet::parse(&bodies))
}

/// Was every query container of the last sized pass laid out at the size that pass was told? A
/// container answers queries on its width, and on its height only with `container-type: size`, so an
/// `inline-size` container growing taller with its content changes nothing.
pub fn containers_hold(
    assumed: &std::collections::HashMap<NodeId, (f32, f32)>,
    laid_out: &std::collections::HashMap<NodeId, (f32, f32)>,
) -> bool {
    CONTAINERS.with(|c| {
        c.borrow()
            .iter()
            .all(|&(n, both)| same_query_size(assumed.get(&n), laid_out.get(&n), both))
    })
}

fn same_query_size(a: Option<&(f32, f32)>, b: Option<&(f32, f32)>, both: bool) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.0 == b.0 && (!both || a.1 == b.1),
        (a, b) => a.is_none() && b.is_none(),
    }
}

use crate::incr::{INCR_FULL, INCR_MISMATCH, INCR_PASSES, INCR_RESTYLED};

/// Do two computed styles hand a subtree the same things? Every style struct and the custom properties.
fn same_style(a: &ComputedValues, b: &ComputedValues) -> bool {
    macro_rules! same {
        ($($get:ident),*) => { $(a.$get() == b.$get())&&* };
    }
    a.custom_properties() == b.custom_properties()
        && same!(
            get_background,
            get_border,
            get_box,
            get_column,
            get_counters,
            get_effects,
            get_font,
            get_inherited_box,
            get_inherited_table,
            get_inherited_text,
            get_inherited_ui,
            get_list,
            get_margin,
            get_outline,
            get_padding,
            get_position,
            get_svg,
            get_table,
            get_text,
            get_ui
        )
}

/// Publish the root element's computed style to the device: every `rem`/`rlh`/`r*`-metric unit in the
/// document resolves against what is set here.
fn publish_root_style(stylist: &Stylist, cv: &ServoArc<ComputedValues>) {
    stylist
        .device()
        .set_root_font_size(cv.get_font().clone_font_size().computed_size().px());
    // **…and `rlh` is root-relative in exactly the same way, which we were not doing.**
    //
    // Stylo's own `matching.rs` sets these two together, four lines apart, under the comments
    // *"Update root font size for rem units"* and *"Update root line height for rlh units"*.
    // We had the first and not the second, so `rlh` fell back to the device's initial value
    // and resolved against **neither** the root's line-height nor the element's.
    //
    // Chrome-measured, surface audit #44 (t721), root `line-height:2` on `16px` and an
    // element `line-height:20px`: `width:5rlh` is **160** in Chrome and was **96** here —
    // `5 x 19.2`, i.e. `5 x (16 x 1.2)`, the INITIAL `normal` line-height. Not root-relative,
    // not element-relative: initial-relative, which is the one answer no author can predict.
    //
    // ⚠ The map called this capability `works` from tick 509 to tick 721 because the probe
    // behind it tests `width:5lh` and its own receipt says `rlh` was *"not separately
    // geometry-tested"*. The untested half was the broken half.
    // Through the DEVICE's `calc_line_height`, not `ComputedValues`': the latter is
    // gecko-conditional in this build, and the device method is the servo one Stylo itself
    // calls. ⚠ It returns **0** for `line-height: normal` (`device/servo.rs`: *"TODO: compute
    // `normal` from the font metrics"*), so a root that never states a line-height leaves
    // `rlh` at zero rather than at the initial guess — honest, and a named residue, not a
    // regression: the previous value was wrong for every root.
    let root_lh = stylist
        .device()
        .calc_line_height(cv.get_font(), cv.writing_mode, None)
        .0
        .px();
    stylist.device().set_root_line_height(root_lh);
    // **…and the THIRD member of the set, which t722 named and did not build.**
    //
    // `rcap` / `rch` / `rex` / `ric` resolve against the ROOT's font METRICS, and Stylo reads
    // those out of `device.root_style` — a field nothing here ever wrote, so every one of
    // them was measured against the device's default style instead of the document's root.
    // Chrome-measured, root `32px` / element `16px` sans-serif: `10rch` **178 vs 80**,
    // `10rex` **169 vs 73**, `10rcap` **220 vs 105**, while their element-relative twins
    // `10ch`/`10ex`/`10cap` were already **exact** (89/85/110). Every element-relative unit
    // right and every root-relative one wrong is the signature of a root that was never
    // published.
    //
    // `update_root_font_metrics` queries the font stack, which is not free — so it runs only
    // when the document has actually used one of these units, exactly as Stylo's own
    // `matching.rs` gates it (`used_root_font_metrics()`). A page with no `r*` unit pays a
    // bool read.
    stylist.device().set_root_style(&cv);
    if stylist.device().used_root_font_metrics() {
        stylist.device().update_root_font_metrics();
    }
}

/// The real Stylo value cascade over `sheets`' author rules: build a `Stylist`, and for
/// each element match rules with Stylo's selector matcher (via our `selectors::Element`),
/// merge the winning declarations, compute `ComputedValues` with `compute_for_declarations`
/// (no `TElement` instance — `element = None`), and map the result onto our
/// [`ComputedStyle`], inheriting from each element's parent. This is what gives real
/// `var()` / `@media` / full-selector / `font-family` computation.
pub fn cascade_via_stylo(dom: &Dom, sheets: &[Stylesheet], vw: f32, vh: f32) -> StyleMap {
    cascade_via_stylo_sized(dom, sheets, vw, vh, None)
}

/// Every declaration that can feed a `var()` comes from a sheet or a `style=` attribute, so both are
/// analysed together (see [`crate::var_depth`]). Returns the sheets and the `style=` texts to cascade
/// instead, where any differ from the author's.
fn bound_var_depth(dom: &Dom, sheets: &[Stylesheet]) -> (Option<Vec<Stylesheet>>, InlineRewrites) {
    let inline: Vec<(NodeId, std::borrow::Cow<'_, str>)> = dom
        .flat_descendants(dom.root())
        .into_iter()
        .filter_map(|n| Some((n, dom.element(n)?.attr("style")?)))
        .filter(|(_, css)| css.contains("--") || css.contains('\\'))
        .map(|(n, css)| (n, crate::bound_nesting(css)))
        .collect();
    let inline_decls: Vec<_> = inline
        .iter()
        .map(|(_, css)| crate::var_depth::scan(css))
        .collect();
    let all = sheets
        .iter()
        .flat_map(|s| s.var_decls())
        .chain(inline_decls.iter().flatten());
    let Some(bound) = VarBound::new(all) else {
        return (None, InlineRewrites::new());
    };
    let rewritten = sheets
        .iter()
        .map(|s| match bound.rewrite(s.source(), s.var_decls()) {
            std::borrow::Cow::Borrowed(_) => s.clone(),
            std::borrow::Cow::Owned(css) => Stylesheet::parse(&css),
        })
        .collect();
    let inline = inline
        .iter()
        .zip(&inline_decls)
        .filter_map(|((n, css), decls)| match bound.rewrite(css, decls) {
            std::borrow::Cow::Borrowed(_) => None,
            std::borrow::Cow::Owned(css) => Some((*n, css)),
        })
        .collect();
    (Some(rewritten), inline)
}

/// `style=` attributes whose text the cascade replaces.
type InlineRewrites = std::collections::HashMap<NodeId, String>;

/// Does the document use cq units, in a sheet or a `style=` attribute?
fn uses_cq_units(dom: &Dom, sheets: &[Stylesheet]) -> bool {
    sheets.iter().any(|s| s.cq_rewritten().is_some())
        || dom.flat_descendants(dom.root()).into_iter().any(|n| {
            dom.element(n)
                .and_then(|e| e.attr("style"))
                .is_some_and(|css| {
                    matches!(crate::cq_units::rewrite(css), std::borrow::Cow::Owned(_))
                })
        })
}

/// Must this document be cascaded again once layout has sized its query containers? True for
/// `@container` rules, and for cq units when something could be a container.
pub fn needs_container_pass(dom: &Dom, sheets: &[Stylesheet]) -> bool {
    if sheets.iter().any(|s| s.source().contains("@container")) {
        return true;
    }
    let declares = |css: &str| css.contains("container-type") || css.contains("container:");
    uses_cq_units(dom, sheets)
        && (sheets.iter().any(|s| declares(s.source()))
            || dom.flat_descendants(dom.root()).into_iter().any(|n| {
                dom.element(n)
                    .and_then(|e| e.attr("style"))
                    .is_some_and(declares)
            }))
}

/// The custom properties the children (and pseudo-elements) of `node` resolve cq units against, if
/// `node`, styled `cv`, is a query container that layout measured.
fn container_vars_block(
    store: &ElementDataStore,
    node: NodeId,
    cv: &ComputedValues,
    url_data: &UrlExtraData,
    qm: QuirksMode,
) -> Option<PropertyDeclarationBlock> {
    use stylo::values::computed::ContainerType;
    if !store.cq_units() {
        return None;
    }
    let ct = cv.get_box().clone_container_type();
    let both = ct.intersects(ContainerType::SIZE);
    if !both && !ct.intersects(ContainerType::INLINE_SIZE) {
        return None;
    }
    let (w, h) = store.container_size(node)?;
    let css = crate::cq_units::container_vars(Some(w), both.then_some(h));
    Some(parse_style_attribute(
        &css,
        url_data,
        None,
        qm,
        CssRuleType::Style,
    ))
}

/// Walk roots whose subtree was skipped because their own style did not move (USABLE.1.b.a).
pub static PRUNED_SUBTREES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// [`cascade_via_stylo`] with the previous layout pass's per-node **content-box** sizes, which
/// is what makes `@container` rules live: conditions are evaluated per element against its
/// nearest ancestor container (Stylo's own `ContainerCondition::matches`, driven through our
/// `TElement::query_container_size`). Without sizes (`None` — every first pass), container-gated
/// rules stay off: a container query answered before layout has run would be a guess, and the
/// spec's own model is query-after-container-layout.
pub fn cascade_via_stylo_sized(
    dom: &Dom,
    sheets: &[Stylesheet],
    vw: f32,
    vh: f32,
    container_sizes: Option<std::collections::HashMap<NodeId, (f32, f32)>>,
) -> StyleMap {
    // Read off the author's sheets: the rewrite below leaves no cq unit to find.
    let cq_units = uses_cq_units(dom, sheets);
    let doc_scopes: Vec<Option<NodeId>> = sheets.iter().map(|s| s.tree_scope()).collect();
    let needs_sizes = needs_container_pass(dom, sheets);
    let cq_sheets: Option<Vec<Stylesheet>> =
        sheets.iter().any(|s| s.cq_rewritten().is_some()).then(|| {
            sheets
                .iter()
                .map(|s| match s.cq_rewritten() {
                    Some(css) => Stylesheet::parse(css),
                    None => s.clone(),
                })
                .collect()
        });
    let sheets = cq_sheets.as_deref().unwrap_or(sheets);
    // W7.S5.t.css_parse.20261211.a.a: rewrite the custom-property declarations that would substitute
    // into something deep enough to overflow Stylo's recursion, in the sheets and in `style=`.
    let (var_safe_sheets, var_safe_inline) = bound_var_depth(dom, sheets);
    let sheets = var_safe_sheets.as_deref().unwrap_or(sheets);
    // Stylo's `grid_enabled()` reads `layout.grid.enabled` (off by default under the `servo`
    // feature), which makes it drop `display:grid` at parse time. Flip it on once so grid
    // containers cascade. Idempotent + cheap; safe to call every cascade.
    stylo_static_prefs::set_pref!("layout.grid.enabled", true);
    // Same shape for container queries: `container-type`/`container-name` are dropped at parse
    // time unless this pref is on (the `@container` RULE parses regardless — which is how tick
    // 371's probe saw parse alive while the property silently vanished).
    stylo_static_prefs::set_pref!("layout.container-queries.enabled", true);
    // `user-select` (and its `-moz-`/`-webkit-` prefixes) is gated behind Stylo's shared
    // `layout.unimplemented` servo_pref — off by default, so the servo build drops it at parse and
    // every element's computed value stays `auto`. Flip it on so the property cascades and
    // `getComputedStyle(el).userSelect` reflects it.
    //
    // ⚠ **This comment used to end "…so enabling the other properties it also ungates changes
    // nothing we read", and that was measured FALSE at tick 576.** The pref ungates 35 longhands;
    // four are rendered here (`user-select`, `color-scheme`, `mask-image`, `text-overflow`) and the
    // other 31 became *parseable* as a side effect — which is exactly the question `@supports` and
    // `CSS.supports()` answer. So the flip silently promised `backdrop-filter`, `view-transition-name`,
    // the `mask-*` family and 28 more, and every page that feature-detects them threw away a working
    // fallback. `PARSE_ONLY_LONGHANDS` names the 31 and `honest_supports` subtracts them; keep the
    // two in step when this list changes.
    stylo_static_prefs::set_pref!("layout.unimplemented", true);
    // `contrast-color(<color>)` (CSS Color 5, Baseline 2026) is gated behind its own
    // `layout.css.contrast-color.enabled` pref — off by default, so `color: contrast-color(black)` is
    // dropped at parse and the declaration falls back. Flip it on: Stylo then parses the function and
    // computes a `ComputedColor::ContrastColor`, which our color mapping already resolves to the
    // black/white companion through `resolve_to_absolute` (the accessible-theming idiom: pick the
    // legible text color for a dynamic background without JS).
    stylo_static_prefs::set_pref!("layout.css.contrast-color.enabled", true);
    // ⚠⚠⚠ **`writing-mode` IS GATED TOO, AND ITS GATE IS WHY THE PROPERTY WAS INVISIBLE RATHER
    // THAN UNIMPLEMENTED.** `longhands.toml` marks it `servo_pref = "layout.writing-mode.enabled"`,
    // default FALSE, so the servo build dropped `writing-mode: vertical-rl` **at parse time**:
    // every computed value said `horizontal-tb`, `cv.writing_mode` was empty, and Stylo therefore
    // also mapped every LOGICAL declaration (`inline-size`, `margin-block-start`) onto the
    // horizontal physical field. The engine was not missing a feature; it was being told the page
    // had not asked for one. Same shape as `layout.grid.enabled` above, and found the same way —
    // by the computed value reading the initial value on a page that plainly set it.
    stylo_static_prefs::set_pref!("layout.writing-mode.enabled", true);
    // ⚠⚠⚠ **`column-count` / `column-width` ARE GATED THE SAME WAY, AND THE SHORTHAND IS NOT.**
    // Both longhands carry `servo_pref = "layout.columns.enabled"` (default FALSE), so the servo
    // build dropped `column-count: 3` **at parse time** — while `columns: 3`, whose shorthand has no
    // pref of its own, parsed and then expanded into two longhands that were themselves refused. A
    // page therefore got the same answer (`auto`) whichever spelling it used, which is what made
    // this read as "multicol is unimplemented" rather than "multicol is switched off".
    stylo_static_prefs::set_pref!("layout.columns.enabled", true);
    // ⚠⚠⚠ **THE FOURTH PROPERTY FOUND SWITCHED OFF RATHER THAN MISSING — AND THE FIRST ONE
    // `longhands.toml` COULD NOT HAVE TOLD US ABOUT.**
    //
    // `content: "before" / "alt-before"` — the CSS Content 3 alt-text syntax, where everything
    // before the `/` is DRAWN and everything after it is what a screen reader ANNOUNCES. Stylo
    // parses it, but the `/` arm carries
    // `static_prefs::pref!("layout.css.content.alt-text.enabled")` **inside the parser**, so the
    // whole declaration was an unexpected-token error and the author's fallback line won.
    // Chrome-measured, `16px/24px monospace` in a 400px block:
    //
    // ```text
    //   content: "before" / ""     Chrome renders "beforelabel" (106.0 wide)   ours "label" (48.2)
    // ```
    //
    // ⭐ t1358's rule was *"when a CSS feature looks absent, read `longhands.toml` for a
    // `servo_pref`"*. This one is not in `longhands.toml` at all — it is a `pref!` call site in the
    // VALUE parser. **A sweep of the whole crate finds 53 such gates and this engine flips six.**
    //
    // ⚠ And the sweep's second result is the one that keeps the rule honest: of the other 47,
    // `system-ui` (13/39 corpus sites) and `-webkit-fill-available` (3/39) were measured against
    // Chrome and are **already correct** despite their prefs being off. **An unflipped pref is not
    // evidence that a feature is broken** — it is a place to look. Only rows with a measured
    // divergence are flipped here.
    stylo_static_prefs::set_pref!("layout.css.content.alt-text.enabled", true);
    // **The parser's verdict, read off the `Dom` it already handed us.** Everything below that used to
    // say `QuirksMode::NoQuirks` unconditionally now says `qm`. Stylo already implements the quirks
    // themselves (unitless lengths, case-insensitive id/class matching, the `<font size>` table) — this
    // function was simply never telling it which mode the document was in.
    let qm = qm_of(dom);
    // ── W7.H1.a.a.a: on a document with `@container` rules the unsized pass only exists to size the
    // containers; the page re-cascades with those sizes right after it. It is NOT a style change event.
    // Treated as one, every rule an `@container` query gates reads as "changed" twice per restyle, so a
    // transition restarts on every pass, never ends, is sampled mid-flight, and (while any transition
    // runs) holds incremental restyle off for the whole document (npr.org: 58 `.credit` spans, ~0.7 s
    // full cascade on every forced reflow).
    let pre_pass = container_sizes.is_none() && needs_sizes;
    crate::transition::enter_document(dom.serial());
    // ── PERF.1.2.b: may this pass reuse (and refresh) the previous pass's per-node results?
    let force_full = FORCE_FULL.with(|f| f.replace(false));
    let sized = container_sizes.is_some();
    let slot_tl = if sized { &INCR_SIZED } else { &INCR };
    let incr_on = !crate::incr::env_on("MANUK_FULL_RESTYLE") && dom.all_shadow_roots().is_empty();
    let mut planner_sheets: Vec<Stylesheet> = if sized && incr_on {
        sheets.to_vec()
    } else {
        Vec::new()
    };
    let mut incr_base = 0u64;
    let mut incr_html: Vec<(String, String)> = Vec::new();
    let mut incr_sheets: Vec<Stylesheet> = Vec::new();
    let (mut incr_sib, mut incr_empty) = (0u8, false);
    let mut new_fp: Vec<(NodeId, u64)> = Vec::new();
    let mut incr_lrel: Option<(u64, crate::incr::FpMap)> = None;
    let mut plan: Option<(IncrCache, Vec<NodeId>, Vec<NodeId>)> = None;
    let mut slots: Vec<IncrCache> = Vec::new();
    let mut spare: Option<IncrCache> = None;
    // `<html>`'s class list changed and the planner wants to leave `<html>` out of the walk.
    let mut html_flipped = false;
    // USABLE.1.b.a: roots that are only in the plan because a sibling's position MIGHT have moved their
    // style (see `incr_plan_ex`): the walk skips their subtree when their own style came out unchanged.
    let mut prune_roots: std::collections::HashSet<NodeId> = std::collections::HashSet::new();
    // USABLE.1.b.a.a.a: roots that are here only because a deep structural compound (`L ~ n d`) MIGHT
    // have changed what they match; walked selectively (see `crate::incr::selective_need`).
    let mut deep_roots: std::collections::HashSet<NodeId> = std::collections::HashSet::new();
    let mut plan_changed: std::collections::HashSet<NodeId> = std::collections::HashSet::new();
    if incr_on {
        slots = slot_tl.with(|c| std::mem::take(&mut *c.borrow_mut()));
        if force_full {
            slots.clear();
        }
        let metas: Vec<crate::incr::CacheMeta> = slots
            .iter()
            .map(|c| crate::incr::CacheMeta {
                html: &c.html,
                base: c.base,
                sheets: &c.sheets,
                sib: c.sib,
                empty: c.empty,
            })
            .collect();
        if sized {
            planner_sheets.extend(container_rule_bodies(sheets));
        }
        let sheets_seen: &[Stylesheet] = if sized { &planner_sheets } else { sheets };
        let pick = crate::incr::incr_pick(&metas, dom, sheets_seen, vw, vh);
        drop(metas);
        let cached = pick.map(|i| slots.remove(i));
        let prep = crate::incr::incr_prepare(
            cached.as_ref().map(|c| crate::incr::CacheMeta {
                html: &c.html,
                base: c.base,
                sheets: &c.sheets,
                sib: c.sib,
                empty: c.empty,
            }),
            false,
            dom,
            sheets_seen,
            vw,
            vh,
        );
        incr_base = prep.base;
        incr_html = prep.html.clone();
        (incr_sib, incr_empty) = (prep.sib, prep.empty);
        new_fp = crate::incr::incr_fingerprints(dom, incr_sib, incr_empty, true);
        if incr_sib & crate::incr::SIB_LATER != 0 {
            incr_lrel = crate::incr::SibKeys::of(sheets_seen).left_relevance(dom);
        }
        if let Some(c) = cached {
            html_flipped = prep.ignore_html && c.html != prep.html;
            let planned = if prep.usable {
                // What can move a clean element's style besides the `Dom` and the sheets: the
                // animation/transition clock, and a query container laid out at a different size.
                let mut extra = prep.extra.clone();
                extra.extend(
                    c.volatile
                        .iter()
                        .copied()
                        .chain(crate::transition::running_nodes())
                        .filter(|&n| dom.is_element(n) && dom.parent(n).is_some()),
                );
                if let Some(now) = &container_sizes {
                    extra.extend(
                        c.cvs
                            .iter()
                            .filter(|(n, cv)| {
                                let t = cv.get_box().clone_container_type();
                                !t.is_normal()
                                    && !same_query_size(
                                        c.cq.get(*n),
                                        now.get(*n),
                                        t.intersects(
                                            stylo::values::specified::box_::ContainerType::SIZE,
                                        ),
                                    )
                            })
                            .map(|(n, _)| *n),
                    );
                }
                crate::incr::incr_plan_ex(
                    &c.fp,
                    incr_sib,
                    dom,
                    &new_fp,
                    &extra,
                    prep.ignore_html,
                    sheets_seen,
                    None,
                    &prep.extra,
                    Some(&mut prune_roots),
                    Some(&mut deep_roots),
                    match (&c.lrel, &incr_lrel) {
                        (Some((a, old)), Some((b, new))) if a == b => Some((old, new)),
                        _ => None,
                    },
                )
            } else {
                None
            };
            match planned {
                Some((roots, removed, changed)) => {
                    plan_changed = changed;
                    plan = Some((c, roots, removed))
                }
                // untouched by this pass: stays as the second slot
                None => spare = Some(c),
            }
        }
        if crate::incr::env_on("MANUK_INCR_TRACE") {
            eprintln!(
                "INCR stylo: nodes={} reuse={} sib={} extra={} planned_roots={:?}",
                new_fp.len(),
                prep.usable,
                incr_sib,
                prep.extra.len(),
                plan.as_ref().map(|p| p.1.len())
            );
        }
        incr_sheets = prep.sheets;
    }
    let mut incr = plan.is_some();
    // Elements this pass styled from the animation/transition clock (see `IncrCache::volatile`).
    let mut volatile: Vec<NodeId> = Vec::new();
    let verify_sizes = if crate::incr::env_on("MANUK_INCR_VERIFY") {
        container_sizes.clone()
    } else {
        None
    };
    let mut cq_sizes = std::collections::HashMap::new();
    let mut walked = 0u64;
    // USABLE.1.b…b.a.a.a: a warm pass re-parsed every sheet (~12 ms on the apnews-shaped page) although
    // the sources are byte-identical. The parsed sheets and the lock they were wrapped with are kept
    // keyed on (sources, quirks); MANUK_NO_SHEET_CACHE=1 bypasses it (the gate's red mutant).
    // ⚠⚠ **A SHADOW ROOT'S SHEETS GO IN WITH THEIR SCOPE** (FL.H1.6). The caller passes document
    // sheets only; these are matched against elements inside their own root (`in_scope`). Handed in
    // unscoped, pypi.org's donation widget's `.banner` moved the page's own hero off screen.
    let shadow = MinimalCascade::collect_shadow_stylesheets(dom);
    let shadow_sheets: Vec<Stylesheet> = shadow.iter().map(|s| s.sheet.clone()).collect();
    // Same bound on deep `var()` chains as the document sheets get (`style=` is already covered).
    let shadow_safe = bound_var_depth(dom, &shadow_sheets).0;
    let shadow_sheets = shadow_safe.unwrap_or(shadow_sheets);
    let sheet_key: Option<u64> = if crate::incr::env_on("MANUK_NO_SHEET_CACHE") {
        None
    } else {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        UA_CSS.hash(&mut h);
        format!("{:?}", qm).hash(&mut h);
        for scope in doc_scopes
            .iter()
            .copied()
            .chain(shadow.iter().map(|s| s.scope))
        {
            scope.map(|n| n.0).hash(&mut h);
        }
        for sh in sheets.iter().chain(&shadow_sheets) {
            sh.source().hash(&mut h);
        }
        Some(h.finish())
    };
    let cached_sheets = sheet_key.and_then(|k| {
        SHEET_CACHE.with(|c| {
            c.borrow()
                .as_ref()
                .filter(|(ck, _, _)| *ck == k)
                .map(|(_, l, v)| (l.clone(), v.clone()))
        })
    });
    let lock = match &cached_sheets {
        Some((l, _)) => l.clone(),
        None => SharedRwLock::new(),
    };
    let Ok(url) = ::url::Url::parse("about:manuk") else {
        return MinimalCascade.cascade(dom, sheets);
    };
    let url_data = UrlExtraData(ServoArc::new(url));

    let mut ph = Phases::default();
    #[cfg(not(target_arch = "wasm32"))]
    let t_all = std::time::Instant::now();
    // Snapshot, not reset — the counter is monotonic (see `pseudo_tail`).
    let tail0 = pseudo_tail();
    // USABLE.1.b…b.a.a: stage clock for the phases the per-call timers never covered. Reads 0 off
    // profiling and on wasm, where there is no clock.
    let at = || -> u128 {
        #[cfg(not(target_arch = "wasm32"))]
        if profiling() {
            return t_all.elapsed().as_nanos();
        }
        0
    };
    // Parse each sheet's raw source with Stylo's own parser; keep the Arcs so we can
    // iterate their compiled rules for matching.
    let mut stylo_sheets: Vec<ServoArc<StyloStylesheet>> = Vec::new();
    let mut stylist = Stylist::new(make_device(vw, vh, qm), qm);
    // ── THE UA SHEET IS A UA-ORIGIN SHEET, and saying so is the whole of the cascade's first sort.
    //
    // This used to hand `UA_CSS` to the Stylist as `Origin::Author` on the reasoning that it is
    // appended FIRST, so author rules override it. That confuses two different tie-breaks. The
    // cascade sorts by **origin, then importance, then specificity, and only then document order**
    // — so as an author sheet, `body { margin: 8px }` (specificity 0,0,1) beat an author
    // `* { margin: 0 }` (0,0,0), which is on a large fraction of the open web: it is the first rule
    // of Tailwind's preflight, of Normalize, and of every hand-rolled reset since 2004. A reset is
    // deliberately written with the WEAKEST possible selector, which is exactly the shape that loses
    // a specificity tie-break — so being one origin too high made this sheet beat the rules that
    // exist to override it. Measured against live Chromium at tick 556: Chromium `body [0 0 1200×92]`,
    // ours `[8 8 1184×91]`, and the 8px was the smallest instance (`ul,ol { padding-left: 40px }`
    // and `blockquote { margin: 1em 40px }` survived a reset the same way).
    //
    // The origin is declared HERE and consumed by `origin_rank` in `RuleIndex`/`PseudoIndex`,
    // because the Stylist's own cascade is not what decides this page: this engine matches through
    // its own `RuleIndex` and merges the winners itself (see `cascade_element`). Stamping the sheet
    // truthfully is what lets that merge sort on origin instead of on position.
    let ua_sheet = Stylesheet::parse(UA_CSS);
    let all_sheets: Vec<&Stylesheet> = std::iter::once(&ua_sheet)
        .chain(sheets.iter())
        .chain(shadow_sheets.iter())
        .collect();
    // Parallel to `all_sheets`: `None` = a UA or document sheet.
    let scopes: Vec<Option<NodeId>> = std::iter::once(None)
        .chain(doc_scopes.iter().copied())
        .chain(shadow.iter().map(|s| s.scope))
        .collect();
    {
        let guard = lock.read();
        for (i, sheet) in all_sheets.iter().enumerate() {
            if let Some((_, v)) = &cached_sheets {
                let arc = v[i].clone();
                stylist.append_stylesheet(DocumentStyleSheet(arc.clone()), &guard);
                stylo_sheets.push(arc);
                continue;
            }
            let media = ServoArc::new(lock.wrap(MediaList::empty()));
            let origin = if i == 0 {
                Origin::UserAgent
            } else {
                Origin::Author
            };
            let parsed = StyloStylesheet::from_str(
                sheet.source(),
                url_data.clone(),
                origin,
                media,
                lock.clone(),
                None,
                None,
                // THE load-bearing one for the unitless-length quirk: it reaches
                // `ParserContext::quirks_mode`, which is what `AllowQuirks::allowed` consults when
                // deciding whether `width: 100` is 100px or a parse error.
                qm,
                // FL.H1.2.b: no loader here, so Stylo could only drop the rule and log an error for
                // each one. The page layer fetches imports and cascades each as its own sheet.
                AllowImportRules::No,
            );
            let arc = ServoArc::new(parsed);
            stylist.append_stylesheet(DocumentStyleSheet(arc.clone()), &guard);
            stylo_sheets.push(arc);
        }
        timed(&mut ph.flush_ns, || {
            stylist.flush(&StylesheetGuards::same(&guard))
        });
    }
    if let (Some(k), None) = (sheet_key, &cached_sheets) {
        SHEET_CACHE.with(|c| *c.borrow_mut() = Some((k, lock.clone(), stylo_sheets.clone())));
    }

    CASCADES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut store = ElementDataStore::new();
    // The sized re-pass: install the laid-out sizes and pre-create every element's data cell,
    // because Stylo's container lookup reads each ANCESTOR's `borrow_data()` primary style to
    // filter by `container-type`/`container-name` — the preorder walk below fills the styles in
    // before any descendant queries them. On the unsized pass none of this is needed (container
    // rules are held off wholesale), so non-container pages pay nothing.
    let cq_active = container_sizes.is_some();
    if let Some(sizes) = container_sizes {
        if incr_on {
            cq_sizes = sizes.clone();
        }
        store.set_container_sizes(sizes);
        if cq_units {
            store.set_cq_units();
        }
        for n in dom.flat_descendants(dom.root()) {
            if dom.is_element(n) {
                store.ensure(n);
            }
        }
        // An incremental walk starts below the root, so the clean ancestors a container query reads
        // have to be published from the previous pass.
        if let Some((c, _, _)) = &plan {
            for (n, cv) in &c.cvs {
                if let Some(mut d) = store.borrow_mut(*n) {
                    d.styles.primary = Some(cv.clone());
                }
            }
        }
    }
    let store = store;
    let guard = lock.read();
    let guards = StylesheetGuards::same(&guard);

    // Built ONCE for the document, not once per element. This is what turns the cascade from
    // O(elements × rules) into O(elements × rules-that-could-match).
    // ⚠ `Instant::now()` PANICS on `wasm32-unknown-unknown` — there is no clock there
    // (`std::sys::pal::wasm::unsupported::time`). One debug-only timing line took down the ENTIRE
    // cascade in the browser demo, and the failure surfaced as `RuntimeError: unreachable` from inside
    // the wasm module — a diagnosis that points nowhere near a `tracing::debug!`.
    //
    // A measurement must never be able to break the thing it measures.
    #[cfg(not(target_arch = "wasm32"))]
    let _ti = std::time::Instant::now();
    let t_index0 = at();
    let vwh = (format!("{:?}", vw), format!("{:?}", vh));
    let vp_key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        vwh.hash(&mut h);
        h.finish()
    };
    let cached_index = match (sheet_key, &cached_sheets) {
        (Some(k), Some(_)) if !crate::incr::env_on("MANUK_NO_INDEX_CACHE") => {
            INDEX_CACHE.with(|c| {
                c.borrow()
                    .as_ref()
                    .filter(|(ck, cv, _, _, _)| *ck == k && *cv == vp_key)
                    .map(|(_, _, _, i, p)| (i.clone(), p.clone()))
            })
        }
        _ => None,
    };
    let (index, pseudo_index) = if let Some(hit) = cached_index {
        hit
    } else {
        let mut index = RuleIndex::build(&stylo_sheets, &scopes, &guard, stylist.device(), qm);
        {
            // The `@container` supplement — author sheets only (the UA sheet has none).
            let author: Vec<&Stylesheet> = sheets.iter().collect();
            index.add_container_supplement(&author, &lock, &url_data, &guard, stylist.device(), qm);
        }
        let index = std::rc::Rc::new(index);
        #[cfg(not(target_arch = "wasm32"))]
        tracing::debug!(
            ms = _ti.elapsed().as_millis(),
            rules = index.rules.len(),
            universal = index.universal.len(),
            by_class = index.by_class.len(),
            by_tag = index.by_tag.len(),
            by_id = index.by_id.len(),
            "RULEINDEX"
        );
        // The ::before/::after rules, hoisted out of the sheet tree ONCE — the same trick `RuleIndex`
        // plays for element rules, applied to the path that never got it. See `PseudoIndex`.
        let pseudo_index = std::rc::Rc::new(PseudoIndex::build(
            &stylo_sheets,
            &scopes,
            &guard,
            stylist.device(),
            qm,
        ));
        if let (Some(k), false) = (sheet_key, crate::incr::env_on("MANUK_NO_INDEX_CACHE")) {
            INDEX_CACHE.with(|c| {
                *c.borrow_mut() = Some((k, vp_key, 0, index.clone(), pseudo_index.clone()))
            });
        }
        (index, pseudo_index)
    };
    let t_index1 = at();
    let mut candidates: Vec<u32> = Vec::new();
    let mut caches = SelectorCaches::default();
    let mut pseudo_caches = SelectorCaches::default();

    // The recovered-property cascade (see the merge loop below) — computed BEFORE the Stylo walk
    // because ONE recovered property must be visible to `apply_presentational_hints` inside the
    // walk: `field-sizing: content` stands the UA intrinsic-width hints down, so it has to be on
    // the style before the hint decides to fire (the other recovered properties merge after).
    let minimal;
    let mut rec_prev: Option<RecMap> = None;
    let mut fold_prev: Option<FoldMemo> = None;
    let mut has_prev: Option<std::sync::Arc<crate::HasMemo>> = None;
    // (PREV generation the last pass published, nodes it overrode, nodes removed since) of the cache this
    // pass continues: the delta `publish_pass_delta` needs.
    let mut prev_delta_from: Option<(u64, Vec<NodeId>, Vec<NodeId>)> = None;
    let mut walked_nodes: Vec<NodeId> = Vec::new();
    let mut fill_prev: Option<(Vec<NodeId>, u32)> = None;
    let mut map: StyleMap;
    // Preorder walk so a parent's ComputedValues exists before its children's cascade.
    let mut parent_cv: std::collections::HashMap<NodeId, ServoArc<ComputedValues>>;
    let walk_roots: Vec<NodeId>;
    // W7.H6.1.a.a.a.a.a — "`<html>`'s own style did not move" was decided by the MinimalCascade, but what
    // the clean nodes keep is Stylo's: custom properties, `calc()` root font sizes, `writing-mode`,
    // `zoom` and `color-scheme` moved under it unseen. Ask Stylo, before the device learns the cached
    // root style; anything moved means the whole document inherits something new.
    let mut self_only: Option<NodeId> = None;
    if html_flipped {
        let html = dom.children(dom.root()).find(|&c| dom.is_element(c));
        if let (Some((c, _, _)), Some(html)) = (plan.as_ref(), html) {
            let now = cascade_one_element(
                &stylist,
                &index,
                &mut candidates,
                &mut caches,
                &lock,
                &url_data,
                &guard,
                &guards,
                &StyloElement::new(dom, html, &store),
                html,
                &c.cvs,
                dom,
                cq_active,
                &[],
                &var_safe_inline,
            );
            if c.cvs.get(&html).is_some_and(|was| same_style(was, &now)) {
                self_only = Some(html);
            } else {
                if crate::incr::env_on("MANUK_INCR_TRACE") {
                    eprintln!("INCR stylo: full, <html> computed style moved with its class list");
                }
                plan = None;
                incr = false;
            }
        }
    }
    // selective roots -> (need, full) sets, built once per pass for both walks
    let mut needs: std::collections::HashMap<NodeId, (crate::incr::FastSet, crate::incr::FastSet)> =
        std::collections::HashMap::new();
    if let Some((c, mut roots, removed)) = plan.take() {
        let IncrCache {
            walk,
            minimal: mut m,
            cvs,
            volatile: mut was_volatile,
            rec,
            fold,
            has,
            prev_gen,
            prev_over,
            fill,
            ..
        } = c;
        fill_prev = Some(fill);
        prev_delta_from = Some((prev_gen, prev_over, removed.clone()));
        rec_prev = Some(rec);
        fold_prev = Some(fold);
        has_prev = has;
        // Still-live volatile nodes are all in `roots` (or under one), so the walk re-records them.
        was_volatile.clear();
        map = walk;
        parent_cv = cvs;
        // W7.H1.a.a.a: the walk starts below `<html>`, so this pass's new device has to be told the
        // root's font size / line height / metrics, or every `rem` in a restyled subtree resolves
        // against 16px (npr.org's `html { font-size: 62.5% }`: 1.6x too large).
        if let Some(cv) = dom
            .children(dom.root())
            .find(|&c| dom.is_element(c))
            .and_then(|h| parent_cv.get(&h))
        {
            publish_root_style(&stylist, cv);
        }
        for n in &removed {
            map.remove(n);
            m.remove(n);
            parent_cv.remove(n);
        }
        // USABLE.1.b.a.a.a.b: the minimal cascade follows the same selective set as the Stylo walk below
        // (a pruned subtree keeps its old minimal entries, which `recover` reads).
        let sib_keys = if deep_roots.is_empty() {
            None
        } else {
            // the same sheets the planner read (the sized pass adds its `@container` rule bodies)
            Some(crate::incr::SibKeys::of(if sized {
                &planner_sheets
            } else {
                sheets
            }))
        };
        let plan_changed_fast: crate::incr::FastSet = plan_changed.iter().copied().collect();
        for &r in &roots {
            if deep_roots.contains(&r) || prune_roots.contains(&r) {
                let need = match (&sib_keys, deep_roots.contains(&r)) {
                    (Some(k), true) => crate::incr::selective_need(k, dom, r, &plan_changed_fast),
                    _ => Default::default(),
                };
                needs.insert(r, need);
            }
        }
        timed(&mut ph.minimal_ns, || {
            MinimalCascade.cascade_subtrees_selective(dom, sheets, &roots, &needs, &mut m)
        });
        minimal = m;
        // Restyled without its subtree (its `::before`/`::after` rules may name the flipped class).
        roots.extend(self_only);
        walk_roots = roots;
    } else {
        minimal = timed(&mut ph.minimal_ns, || MinimalCascade.cascade(dom, sheets));
        map = StyleMap::new();
        parent_cv = std::collections::HashMap::new();
        walk_roots = vec![dom.root()];
    }
    // The BEFORE-CHANGE style table this pass is building — see `crate::transition`. Built fresh
    // and published wholesale at the end of the walk, so a node the document no longer contains
    // stops being remembered in the same instant it stops being cascaded.
    let mut next_prev: std::collections::HashMap<NodeId, ServoArc<ComputedValues>> =
        std::collections::HashMap::new();
    let no_need: (crate::incr::FastSet, crate::incr::FastSet) = Default::default();
    let t_walk0 = at();
    for walk_root in walk_roots {
        let walked_before_root = walked;
        // USABLE.1.b.a.a.a — a SELECTIVE walk: below an element whose style came out unchanged only the
        // nodes in `need` can have moved (a deep root: its compounds' subjects and the changed nodes
        // under it; a prune root: none, its changed descendants are roots of their own), so the walk
        // descends only toward them. A changed node under a deep root has its subtree walked whole.
        let selective_root = deep_roots.contains(&walk_root) || prune_roots.contains(&walk_root);
        let need = needs.remove(&walk_root).unwrap_or_default();
        let need = if selective_root { &need } else { &no_need };
        let mut stack: Vec<(NodeId, bool)> = vec![(walk_root, selective_root)];
        while let Some((node, selective)) = stack.pop() {
            // Push children (reverse so we pop them in document order).
            // **The FLAT tree.** Walking `children()` skips shadow roots entirely — they hang off the
            // host in their own field — so every node inside every web component went unstyled. And an
            // unstyled node is not merely mis-styled: `is_rendered` drops it from the render tree, so the
            // whole component produced ZERO boxes. Lit rendered nothing; so does every design system on
            // the web.
            let kids: Vec<NodeId> = dom.flat_children(node);
            let stack_before_kids = stack.len();
            let kids_selective = selective && !need.1.contains(&node);
            if self_only != Some(node) {
                for &k in kids.iter().rev() {
                    stack.push((k, kids_selective));
                }
            }
            if !dom.is_element(node) {
                // Text/other non-element nodes have no cascade of their own but inherit their
                // parent element's computed style. Layout indexes a style for *every* node it
                // walks, so — like MinimalCascade — we must give them one. The preorder walk
                // guarantees the parent is already in `map`.
                if let Some(parent) = dom.parent(node) {
                    if let Some(ps) = map.get(&parent).cloned() {
                        map.insert(node, ps);
                    }
                }
                continue;
            }
            walked += 1;
            let el = StyloElement::new(dom, node, &store);
            let mut cv = timed(&mut ph.element_ns, || {
                cascade_one_element(
                    &stylist,
                    &index,
                    &mut candidates,
                    &mut caches,
                    &lock,
                    &url_data,
                    &guard,
                    &guards,
                    &el,
                    node,
                    &parent_cv,
                    dom,
                    cq_active,
                    &[],
                    &var_safe_inline,
                )
            });
            // ── **`@keyframes`, INTERPOLATED — see `crate::animation`.**
            //
            // Gated on Stylo's own `specifies_animations()`, which is
            // `animation_name_iter().any(|n| !n.is_none())` — the same predicate `stylo_map.rs` already
            // uses for the opacity reveal-hack, so the two cannot drift into disagreeing about which
            // elements are animating. A page with no `animation-name` anywhere pays one bool read per
            // element and nothing else.
            if cv.get_ui().specifies_animations() {
                volatile.push(node);
                let samples = crate::animation::samples_for(&stylist, &guard, el, node, &cv);
                // **One final cascade for ALL of them, not one per animation.** `animation-name` is a
                // list and a later entry beats an earlier one on the properties they share; cascading
                // per-sample would instead throw the earlier sample away, because each sample's own
                // from/to pair is built from the UNDERLYING style by definition. Appending in list
                // order and merging once gives the spec's precedence for free — `merge_ascending`
                // keeps the last-pushed occurrence.
                let mut mixed: Vec<PropertyDeclaration> = Vec::new();
                // ⚠⚠⚠ **AN ENDPOINT SHORT-CIRCUIT WAS BUILT HERE, MEASURED, AND REMOVED — read this
                // before building it again.** The clock is still 0, so every animation on a real page
                // sits at progress exactly 0; taking the from-side cascade directly there looks exact
                // and halves the cost. It is NOT exact. `a.animate(&b, 0.0)` is not `a`: interpolating
                // `transform: none` with `scale(2)` at 0 yields `matrix(1,0,0,1,0,0)`, not `none`, and
                // the same round-trip through `to_animated_value`/`uncompute` normalises other types
                // too. **It cost 36 subtests in `css/css-transforms` and this gate did not see it** —
                // `g_keyframe_interpolation` was byte-identical with the fast path forced off, which is
                // exactly the "a fast path must be predicate-IDENTICAL" trap: the equivalence was
                // checked against too small a population. The right cure for the cost is the animation
                // clock (which makes progress-0 rare) or a memo, never a second answer.
                for s in &samples {
                    // The two bracketing keyframes as FULLY CASCADED styles, not as declaration
                    // blocks: interpolation is defined on computed values, and re-running the
                    // element's own cascade with the keyframe appended is what makes a property the
                    // keyframe never mentions fall back to the underlying value on both sides.
                    let a = cascade_one_element(
                        &stylist,
                        &index,
                        &mut candidates,
                        &mut caches,
                        &lock,
                        &url_data,
                        &guard,
                        &guards,
                        &el,
                        node,
                        &parent_cv,
                        dom,
                        cq_active,
                        &s.from,
                        &var_safe_inline,
                    );
                    let b = cascade_one_element(
                        &stylist,
                        &index,
                        &mut candidates,
                        &mut caches,
                        &lock,
                        &url_data,
                        &guard,
                        &guards,
                        &el,
                        node,
                        &parent_cv,
                        dom,
                        cq_active,
                        &s.to,
                        &var_safe_inline,
                    );
                    // ⚠ `cv` is the element's own cascade with NO keyframe mixed in — the
                    // *underlying* value `animation-composition: add` adds to. It is the same `cv`
                    // that would have been published if this element were not animating, which is
                    // exactly the spec's definition of the underlying value.
                    mixed.extend(crate::animation::interpolate(s, &a, &b, &cv));
                }
                if !mixed.is_empty() {
                    cv = cascade_one_element(
                        &stylist,
                        &index,
                        &mut candidates,
                        &mut caches,
                        &lock,
                        &url_data,
                        &guard,
                        &guards,
                        &el,
                        node,
                        &parent_cv,
                        dom,
                        cq_active,
                        &mixed,
                        &var_safe_inline,
                    );
                }
            }
            // ── **CSS TRANSITIONS, INTERPOLATED — see `crate::transition`.**
            //
            // ⚠ **AFTER the animation mix and not before it**, because CSS Cascade 5 orders the
            // transition origin ABOVE the animation one. So a property that is both animated and
            // transitioning interpolates towards its *animated* value, which is what `after` here is.
            //
            // ⚠⚠⚠ **THE BEFORE-CHANGE VALUE IS KEPT WHILE THE TRANSITION RUNS, AND THAT IS NOT AN
            // OPTIMISATION.** Overwriting it every pass makes a transition survive exactly one cascade:
            // the next recalc would see `before == after` and answer the end state. WPT's
            // `interpolation-testcommon.js` makes that failure certain rather than unlikely — it runs
            // `interpolate()` on EVERY target and only then `measure()`s them, so the first target is
            // re-cascaded once per later target before anybody reads it.
            let mut transitioning = false;
            // The cheap gate every element of every page pays: is any transition-delay negative? While
            // the document clock is 0 nothing else can be running (see `crate::transition`'s guard).
            if !pre_pass && crate::transition::may_be_running_for(node, &cv) {
                // CSS Transitions §starting: an element with no rendered before-change style (it was
                // `display:none`) has nothing to transition from — it jumps to the after-change value.
                // The same holds when the after-change style is not rendered: nothing starts.
                let not_rendered = |c: &ComputedValues| {
                    c.get_box().clone_display() == stylo::values::specified::box_::Display::None
                };
                if let Some(before) = crate::transition::prev_style(node)
                    .filter(|b| !not_rendered(b) && !not_rendered(&cv))
                {
                    // Memoised on `(before, after, clock)` — see `crate::transition::MEMO`. Without
                    // it the `transition-property: all` expansion is ~200 animated-value pairs per
                    // element per recalc, which WPT's own harness turns quadratic.
                    //
                    // ⚠ The memo can only HIT because of the `next_prev.insert(node, before)` two
                    // lines below: the same `Arc` is handed back every pass while the transition
                    // runs, so the memo's pointer test on `before` holds. Overwrite that and the
                    // memo silently degrades to a full sample on every recalc — and, worse, the
                    // transition itself collapses to its end state (see the note above).
                    //
                    // ⚠⚠ It is a COST reduction and NOT a determinism fix; that was measured at
                    // t1312 and the first version of this comment claimed otherwise.
                    let mixed = if crate::transition::realtime_clock_ms().is_some() {
                        crate::transition::sample_realtime(node, &before, &cv)
                    } else {
                        crate::transition::sample_memoized(node, &before, &cv)
                    };
                    if !mixed.is_empty() {
                        transitioning = true;
                        volatile.push(node);
                        // The before-change style is what this element keeps remembering until the
                        // transition ends.
                        next_prev.insert(node, before);
                        cv = cascade_one_element(
                            &stylist,
                            &index,
                            &mut candidates,
                            &mut caches,
                            &lock,
                            &url_data,
                            &guard,
                            &guards,
                            &el,
                            node,
                            &parent_cv,
                            dom,
                            cq_active,
                            &mixed,
                            &var_safe_inline,
                        );
                    }
                }
            }
            if !transitioning {
                next_prev.insert(node, cv.clone());
            }
            // **`rem` is root-relative.** The device carries the root font size that every `rem` in the
            // document resolves against, and it starts at the initial 16px. Unless it is updated once
            // the root element's own font size is known, `html{font-size:62.5%}` — the "1rem = 10px"
            // idiom half the web is built on — silently leaves every `rem` 60% too large, and
            // `html{font-size:118%}` leaves them all too small. Set it as soon as the root is cascaded;
            // the preorder walk reaches `<html>` first, and its OWN `rem` values still resolve against
            // the initial size, which is exactly what CSS specifies.
            if dom.tag_name(node) == Some("html") {
                publish_root_style(&stylist, &cv);
            }
            let mut cs = timed(&mut ph.computed_ns, || to_computed_style(&cv));
            // `field-sizing` predates stylo 0.19, so it is recovered from MinimalCascade — and it must
            // be recovered HERE, before the hints, because its whole job is to veto the UA
            // intrinsic-width hint below.
            if let Some(m) = minimal.get(&node) {
                cs.field_sizing_content = m.field_sizing_content;
                // `appearance: none` — same gecko-only fence, and it must land before the hints for
                // the same reason: a `<select>`'s reserved arrow width is decided downstream of it.
                cs.appearance = m.appearance;
                // ⚠ Stylo`s `clone_display` is BLOCKIFIED for an out-of-flow box; the MinimalCascade`s
                // is not, and the static-position rule needs the un-blockified one. Copied for the
                // same reason `appearance` is: Stylo cannot answer it and the other cascade can.
                cs.display_in_flow = m.display_in_flow;
                // ⭐ `counter-set` is `engine = "gecko"` in `longhands.toml` — it does **not exist** in
                // stylo's servo build, so there is no `clone_counter_set()` to call and no pref that
                // brings one back. Same fence as `appearance` above, and the same answer: the other
                // cascade can parse it, so recover it from there.
                //
                // ⚠ This is a THIRD shape in the "why is this property missing" family, and the three
                // are distinguished by where the gate lives: a `servo_pref` row in `longhands.toml`
                // (t1358 multicol), a `static_prefs::pref!` call inside a value parser (t1369 the
                // `content` alt syntax), and `engine = "gecko"` — which no flag reaches at all.
                cs.counter_set = m.counter_set.clone();
                // ⚠ **A FOURTH MEMBER OF THE SAME FAMILY, AND THE SIMPLEST ONE.** `list-item` is not a
                // `crate::Display` — it collapses to `Block` in BOTH cascades on purpose, because it is
                // block-level and the marker is generated elsewhere. So neither `clone_display()` nor
                // our own enum can carry it, and the *computed value* answered `block` on every `<li>`
                // and every `<summary>` on the web. The MinimalCascade tracks the keyword beside the
                // collapse (`ComputedStyle::list_item`); recovered here for exactly the reason
                // `appearance` and `counter_set` are.
                cs.list_item = m.list_item;
            }
            timed(&mut ph.hints_ns, || {
                apply_presentational_hints(dom, node, &mut cs)
            });
            // `::before` / `::after` — generated content, cascaded against this element as its parent.
            use stylo::selector_parser::PseudoElement as Pe;
            if !pseudo_index.is_empty() {
                timed(&mut ph.pseudo_ns, || {
                    cs.before = cascade_pseudo(
                        &stylist,
                        &pseudo_index,
                        &mut pseudo_caches,
                        &lock,
                        &guard,
                        &guards,
                        &el,
                        &url_data,
                        &cv,
                        Pe::Before,
                    )
                    .map(Box::new);
                    cs.after = cascade_pseudo(
                        &stylist,
                        &pseudo_index,
                        &mut pseudo_caches,
                        &lock,
                        &guard,
                        &guards,
                        &el,
                        &url_data,
                        &cv,
                        Pe::After,
                    )
                    .map(Box::new);
                    // ⚠⚠ **AND THE PSEUDOS NEED `counter-set` RECOVERED TOO, WHICH IS WHERE AUTHORS
                    // ACTUALLY WRITE IT.** `li::before { counter-set: item 5; content: counter(item) }`
                    // is the shape; recovering the property only onto the ELEMENT fixes the case nobody
                    // writes — the same half-fix t1372 made with `attr()` one tick earlier, in the same
                    // file, for the same reason. Stylo cannot answer this one at all (`engine = "gecko"`
                    // in `longhands.toml`), so the value comes from the other cascade's pseudo.
                    if let Some(m) = minimal.get(&node) {
                        for (dst, src) in [
                            (cs.before.as_mut(), m.before.as_ref()),
                            (cs.after.as_mut(), m.after.as_ref()),
                        ] {
                            if let (Some(d), Some(sm)) = (dst, src) {
                                d.counter_set = sm.counter_set.clone();
                            }
                        }
                    }
                    // `::first-letter` — NOT generated content: it re-styles the first typographic
                    // letter of the element's first line, and the range it covers is only knowable
                    // once the inline items exist, so the style is carried and layout resolves the
                    // range (CSS 2.1 §5.12.1).
                    cs.first_letter = cascade_pseudo(
                        &stylist,
                        &pseudo_index,
                        &mut pseudo_caches,
                        &lock,
                        &guard,
                        &guards,
                        &el,
                        &url_data,
                        &cv,
                        Pe::FirstLetter,
                    )
                    .map(Box::new);
                });
            }
            if kids_selective
                && self_only != Some(node)
                && map.get(&node).is_some_and(|old| **old == cs)
                && parent_cv.get(&node).is_some_and(|old| same_style(old, &cv))
            {
                stack.truncate(stack_before_kids);
                for &k in kids.iter().rev() {
                    if need.0.contains(&k) {
                        stack.push((k, true));
                    }
                }
                PRUNED_SUBTREES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            map.insert(node, std::sync::Arc::new(cs));
            // On the sized re-pass, publish this element's ComputedValues into Stylo's own data cell:
            // that is where `ContainerCondition::matches` reads an ancestor's `container-type`/`-name`
            // from when a descendant's `@container` rule is evaluated (preorder ⇒ ancestors are
            // published before any descendant asks).
            if cq_active {
                if let Some(mut d) = store.borrow_mut(node) {
                    d.styles.primary = Some(cv.clone());
                }
            }
            walked_nodes.push(node);
            parent_cv.insert(node, cv);
        }
        if incr && walked - walked_before_root > 1000 && crate::incr::env_on("MANUK_INCR_TRACE") {
            eprintln!(
                "INCR bigroot: walked {} under {:?} prune={} attrs={:?}",
                walked - walked_before_root,
                walk_root,
                prune_roots.contains(&walk_root),
                dom.element(walk_root).map(|e| e
                    .attrs
                    .iter()
                    .map(|a| format!(
                        "{}={}",
                        a.name,
                        a.value.chars().take(30).collect::<String>()
                    ))
                    .collect::<Vec<_>>())
            );
        }
    }
    let t_walk1 = at();
    if sized {
        CONTAINERS.with(|c| {
            *c.borrow_mut() = parent_cv
                .iter()
                .filter_map(|(&n, cv)| {
                    let t = cv.get_box().clone_container_type();
                    (!t.is_normal()).then(|| {
                        let both =
                            t.intersects(stylo::values::specified::box_::ContainerType::SIZE);
                        (n, both)
                    })
                })
                .collect()
        });
    }
    // The walk is over: this pass's styles become the next pass's before-change values.
    let (prev_gen, prev_over): (u64, Vec<NodeId>);
    if pre_pass {
        prev_gen = 0;
        prev_over = Vec::new();
        // The sized pass that follows is the style change event; `PREV` stays what it was.
    } else if incr {
        // Clean nodes keep their before-change style (== their cv); a walked node's is what the walk
        // recorded (a transitioning one still holds the value it is moving from).
        // USABLE.1.b…c.c: only the walked nodes, the ones the last pass overrode and the removed ones can
        // differ from what is already published, so say just those (the table is 31k entries).
        let over: Vec<NodeId> = next_prev.keys().copied().collect();
        let applied = prev_delta_from.take().and_then(|(g, old_over, removed)| {
            if crate::incr::env_on("MANUK_NO_PREV_DELTA") {
                return None;
            }
            let upd = walked_nodes.iter().chain(old_over.iter()).filter_map(|n| {
                next_prev
                    .get(n)
                    .or_else(|| parent_cv.get(n))
                    .map(|cv| (*n, cv.clone()))
            });
            crate::transition::publish_pass_delta(g, &removed, upd)
        });
        prev_over = over;
        prev_gen = match applied {
            Some(g) => g,
            None => {
                let mut prev = parent_cv.clone();
                prev.extend(next_prev);
                crate::transition::publish_pass(prev)
            }
        };
    } else {
        prev_over = next_prev.keys().copied().collect();
        prev_gen = crate::transition::publish_pass(next_prev);
    }

    let mut map = if incr_on {
        let mut out = map.clone();
        let (rec, fold, has, fill) = finish_passes(
            dom,
            sheets,
            &mut out,
            &minimal,
            &mut ph,
            rec_prev.take(),
            fold_prev.as_ref(),
            has_prev.as_ref(),
            fill_prev.as_ref(),
        );
        // USABLE.1.b…c.c.b: kept as the preorder list, not hashed (see `FpTable`); MANUK_NO_POST_LEAN=1
        // hashes it here as before (the red mutant).
        let fpm = crate::incr::FpTable::new(new_fp, crate::incr::env_on("MANUK_NO_POST_LEAN"));
        slots.insert(
            0,
            IncrCache {
                html: incr_html,
                base: incr_base,
                sheets: incr_sheets,
                sib: incr_sib,
                empty: incr_empty,
                fp: fpm,
                lrel: incr_lrel,
                walk: map,
                minimal,
                cvs: parent_cv,
                volatile,
                cq: cq_sizes,
                rec,
                fold,
                has,
                prev_gen,
                prev_over,
                fill,
            },
        );
        if let Some(sp) = spare {
            slots.insert(1.min(slots.len()), sp);
        }
        evict_slots(&mut slots);
        slot_tl.with(|c| *c.borrow_mut() = slots);
        out
    } else {
        let _ = finish_passes(
            dom, sheets, &mut map, &minimal, &mut ph, None, None, None, None,
        );
        map
    };
    if incr_on {
        use std::sync::atomic::Ordering::Relaxed;
        if incr {
            INCR_PASSES.fetch_add(1, Relaxed);
            INCR_RESTYLED.fetch_add(walked, Relaxed);
            if crate::incr::env_on("MANUK_INCR_TRACE") {
                eprintln!("INCR stylo: incremental pass walked {walked} elements");
            }
            if crate::incr::env_on("MANUK_INCR_VERIFY") {
                FORCE_FULL.with(|f| f.set(true));
                let full = cascade_via_stylo_sized(dom, sheets, vw, vh, verify_sizes);
                let n_bad = full
                    .iter()
                    .filter(|(n, cs)| map.get(*n) != Some(*cs))
                    .count();
                if n_bad > 0 || full.len() != map.len() {
                    INCR_MISMATCH.fetch_add(1, Relaxed);
                    tracing::error!(
                        nodes_differ = n_bad,
                        full_len = full.len(),
                        incr_len = map.len(),
                        "INCR MISMATCH: incremental restyle disagrees with the full cascade"
                    );
                    if crate::incr::env_on("MANUK_INCR_TRACE") {
                        for (n, cs) in full.iter().filter(|(n, cs)| map.get(*n) != Some(*cs)) {
                            let el = dom.element(*n);
                            eprintln!(
                                "INCR stylo MISMATCH {n:?} <{}> id={:?} class={:?} incr={:?} full={:?}",
                                dom.tag_name(*n).unwrap_or("?"),
                                el.and_then(|e| e.id()),
                                el.map(|e| e.classes().collect::<Vec<_>>()),
                                map.get(n).map(|c| c.display),
                                cs.display,
                            );
                        }
                    }
                }
            }
        } else {
            INCR_FULL.fetch_add(1, Relaxed);
        }
    }

    if profiling() {
        let el_count = map.len();
        let ms = |ns: u128| ns as f64 / 1.0e6;
        #[cfg(not(target_arch = "wasm32"))]
        let total_ns = t_all.elapsed().as_nanos();
        #[cfg(target_arch = "wasm32")]
        let total_ns = 0u128;
        // Whatever the named phases do not account for is reported as its own line rather than
        // spread across them. An instrument whose parts silently sum to the whole is one that
        // cannot tell you it is missing something.
        let (tail_n, tail_m, tail_c, tail_t) = pseudo_tail();
        let t_end = total_ns;
        // Stage segments are disjoint wall-clock intervals; each subtracts the per-call timers that
        // fall inside it so nothing is counted twice.
        let setup_ns = t_index0.saturating_sub(ph.flush_ns);
        let index_ns = t_index1.saturating_sub(t_index0);
        let plan_ns = t_walk0
            .saturating_sub(t_index1)
            .saturating_sub(ph.minimal_ns);
        let walk_other_ns = t_walk1
            .saturating_sub(t_walk0)
            .saturating_sub(ph.element_ns + ph.computed_ns + ph.hints_ns + ph.pseudo_ns);
        let post_ns = t_end
            .saturating_sub(t_walk1)
            .saturating_sub(ph.has_ns + ph.recover_ns);
        let named = setup_ns
            + index_ns
            + plan_ns
            + walk_other_ns
            + post_ns
            + ph.flush_ns
            + ph.minimal_ns
            + ph.element_ns
            + ph.pseudo_ns
            + ph.has_ns
            + ph.computed_ns
            + ph.hints_ns
            + ph.recover_ns;
        tracing::warn!(
            nodes = el_count,
            total_ms = ms(total_ns),
            flush_ms = ms(ph.flush_ns),
            computed_ms = ms(ph.computed_ns),
            hints_ms = ms(ph.hints_ns),
            recover_ms = ms(ph.recover_ns),
            minimal_ms = ms(ph.minimal_ns),
            element_ms = ms(ph.element_ns),
            pseudo_ms = ms(ph.pseudo_ns),
            has_ms = ms(ph.has_ns),
            setup_ms = ms(setup_ns),
            index_ms = ms(index_ns),
            plan_ms = ms(plan_ns),
            walk_other_ms = ms(walk_other_ns),
            post_ms = ms(post_ns),
            unattributed_ms = ms(total_ns.saturating_sub(named)),
            // The split of `pseudo_ms` that bucketing could never reach — see `PSEUDO_TAIL`.
            pseudo_tail_n = tail_n.saturating_sub(tail0.0),
            pseudo_merge_ms = ms((tail_m - tail0.1) * 1000),
            pseudo_compute_ms = ms((tail_c - tail0.2) * 1000),
            pseudo_tocs_ms = ms((tail_t - tail0.3) * 1000),
            "CASCADE PHASES"
        );
    }

    map
}

/// USABLE.1.b…c.c.b: bit 0 — `opacity != 1` (NaN included: the fold's own test); bit 1 — a legacy
/// (`-webkit-*`) `text-align`. Exactly the per-style questions `fold_effective_opacity` and
/// `apply_legacy_block_align` ask of every style before deciding whether to walk.
fn post_flags(cs: &crate::ComputedStyle) -> u8 {
    (cs.opacity != 1.0) as u8 | ((cs.text_align.legacy_block_align().is_some() as u8) << 1)
}

/// The passes that run over the WHOLE style map after the per-node walk: `:has()` supplement,
/// MinimalCascade property recovery, effective opacity, legacy block alignment, shadow-content fill.
/// One function so the full cascade and the incremental one (PERF.1.2.b) cannot drift apart.
fn finish_passes(
    dom: &Dom,
    sheets: &[Stylesheet],
    map: &mut StyleMap,
    minimal: &StyleMap,
    ph: &mut Phases,
    rec_prev: Option<RecMap>,
    fold_prev: Option<&FoldMemo>,
    has_prev: Option<&std::sync::Arc<crate::HasMemo>>,
    fill_prev: Option<&(Vec<NodeId>, u32)>,
) -> (
    RecMap,
    FoldMemo,
    Option<std::sync::Arc<crate::HasMemo>>,
    (Vec<NodeId>, u32),
) {
    // ── **`:has()` — the rules Stylo THREW AWAY.**
    //
    // Stylo's *servo* build hardcodes `parse_has() -> false` (Gecko's returns `true`), so a selector
    // containing `:has()` fails to parse and CSS error-recovery discards the **whole rule**. Its
    // declarations never reach the cascade at all. **13% of the corpus uses `:has()`.**
    //
    // Enabling it upstream costs **vendoring Stylo** — `./stylo` in this repo is a reference checkout
    // that nothing builds; the dependency is `stylo = "0.19"` from crates.io. So this extends the
    // selector engine we already own (the one behind `querySelectorAll`), which is the cheaper rung on
    // the ladder in STATUS.md: *pref → flag delta → **supplement** → module.*
    //
    // Skipped entirely — no walk, no cost — for the ~87% of sheets that contain no `:has()` at all.
    let mut has_new: Option<std::sync::Arc<crate::HasMemo>> = None;
    let has_sheets: Vec<&Stylesheet> = sheets.iter().filter(|sh| sh.has_relative_rules()).collect();
    if !has_sheets.is_empty() {
        let mut applied = 0usize;
        let _t_has = ();
        // Lift the `:has()` selectors out ONCE. This used to happen inside the per-element loop —
        // every rule of every `:has()`-carrying sheet re-walked, its `@media` re-evaluated and each
        // selector re-asked whether it was relative, for every element on the page. See
        // `RelativeRule` for the measurement, including which `n` actually drives it.
        let has_index = crate::RelativeIndex::new(crate::collect_relative_rules(&has_sheets));
        timed(&mut ph.has_ns, || {
            // ⚠⚠⚠ **THE SCOPE THAT MAKES `:has()` LINEAR INSTEAD OF QUADRATIC — Bar 0.**
            // Every element below asks the same `:has()` question of the same few anchors
            // (`main:has(span) span` sends all 75,000 spans of
            // `css/selectors/invalidation/has-complexity.html` up to the one `<main>`), and each ask
            // re-walked that anchor's subtree. Measured 4× per doubling of `n`; the WPT runner
            // reported the test as `CRASH (killed by a signal)` because the watchdog killed a page
            // that had stopped responding.
            //
            // The guard is opened HERE, around a loop that does not mutate the DOM, and closed when
            // it ends — which is the entire safety argument. See `manuk_css::HasMemoScope`.
            let _has_memo = crate::HasMemoScope::new();
            // USABLE.1.b.a.a.a.b.b.a.a.a.a.b: same rules, and nothing a `:has()` rule can read has moved
            // since the last pass (a toggled class no rule names, say) → the same nodes match the same
            // rules; apply those without asking ~32k nodes again. MANUK_NO_HAS_MEMO=1 turns it off.
            let memo_on = !crate::incr::env_on("MANUK_NO_HAS_MEMO");
            let src_key = {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                for sh in &has_sheets {
                    sh.source().hash(&mut h);
                }
                h.finish()
            };
            let fp = if memo_on {
                has_index.memo_fingerprint(dom)
            } else {
                None
            };
            let reuse = match (fp, has_prev) {
                (Some(f), Some(m)) if m.fp == f && has_index.same_rules(m, src_key) => {
                    Some(m.clone())
                }
                _ => None,
            };

            let mut apply_one =
                |map: &mut StyleMap, node: NodeId, winners: Vec<crate::RelativeWinner<'_>>| {
                    let parent_fs = dom
                        .parent(node)
                        .and_then(|p| map.get(&p).map(|s| s.font_size))
                        .unwrap_or(16.0);
                    if let Some(cs) = map.get_mut(&node).map(std::sync::Arc::make_mut) {
                        applied += crate::RelativeIndex::apply(winners, cs, parent_fs);
                    }
                };
            if let Some(m) = reuse {
                let mut applied_memo = m.applied.lock().unwrap_or_else(|e| e.into_inner());
                for (node, idx) in &m.hits {
                    let parent_fs = dom
                        .parent(*node)
                        .and_then(|p| map.get(&p).map(|s| s.font_size))
                        .unwrap_or(16.0);
                    let Some(slot) = map.get_mut(node) else {
                        continue;
                    };
                    if let Some((pre, fs, post)) = applied_memo.get(node) {
                        if std::sync::Arc::ptr_eq(pre, slot) && fs.to_bits() == parent_fs.to_bits()
                        {
                            *slot = post.clone();
                            continue;
                        }
                    }
                    let pre = slot.clone();
                    apply_one(map, *node, has_index.winners_of(idx));
                    if let Some(post) = map.get(node) {
                        applied_memo.insert(*node, (pre, parent_fs, post.clone()));
                    }
                }
                drop(applied_memo);
                has_new = Some(m);
            } else {
                let mut hits: Vec<(NodeId, Vec<u32>)> = Vec::new();
                let nodes: Vec<NodeId> = dom.flat_descendants(dom.root());
                for node in nodes {
                    if !dom.is_element(node) {
                        continue;
                    }
                    // Ask first, clone only on a hit: `make_mut` on a shared Arc deep-copies the style,
                    // and almost no element on a page is the subject of a `:has()` rule.
                    let idx = has_index.matched(dom, node);
                    if idx.is_empty() {
                        continue;
                    }
                    apply_one(map, node, has_index.winners_of(&idx));
                    hits.push((node, idx));
                }
                if let Some(f) = fp {
                    has_new = Some(std::sync::Arc::new(has_index.snapshot(f, src_key, hits)));
                }
            }
        });
        let _ = _t_has;
        tracing::debug!(
            sheets = has_sheets.len(),
            declarations = applied,
            "applied :has() rules that Stylo discarded"
        );
    }

    // `vertical-align` has no computed longhand accessor in stylo 0.19 (it became a
    // CSS-Inline-3 shorthand of alignment-baseline/baseline-shift/baseline-source, and the
    // legacy line-relative `top`/`bottom` keywords aren't exposed there). Recover *only*
    // that one property from MinimalCascade, which parses it correctly from inline styles
    // and stylesheets alike. Targeted patch — everything else stays Stylo's. Could later be
    // narrowed to a vertical-align-only scan to avoid the second cascade.
    // (`minimal` was computed before the walk — `field-sizing` is recovered in-walk, the rest here.)
    let _recover_guard = ();
    // Last pass's map, updated IN PLACE: a node that did not move keeps its entry untouched (rebuilding a
    // 32k-entry HashMap, three Arc clones per node, was most of this stage on a one-class toggle).
    let mut rec_new: RecMap =
        rec_prev.unwrap_or_else(|| RecMap::with_capacity_and_hasher(map.len(), Default::default()));
    // OR of `post_flags` over every style leaving recovery (the loop below visits all of `map`).
    let mut flags = 0u8;
    timed(&mut ph.recover_ns, || {
        for (node, slot) in map.iter_mut() {
            // USABLE.1.b.a.a.a.b.b: the recovery is a pure function of (this node's style going in,
            // its MinimalCascade entry). Unchanged on both counts since the last pass → last pass's
            // answer, with no deep copy. A node a `:has()` rule touched holds a fresh Arc, so it never
            // matches here.
            let m_arc = minimal.get(node);
            if let Some(p) = rec_new.get(node) {
                let same_min = match (&p.1, m_arc) {
                    (None, None) => true,
                    (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
                    _ => false,
                };
                if same_min && std::sync::Arc::ptr_eq(&p.0, slot) {
                    *slot = p.2.clone();
                    flags |= p.3;
                    continue;
                }
            }
            let src = slot.clone();
            let cs = std::sync::Arc::make_mut(slot);
            if let Some(m) = minimal.get(node) {
                cs.vertical_align = m.vertical_align;
                // `visibility` is not exposed by Stylo's servo build. It is NOT optional: the modern
                // web hides dropdowns/modals/tooltips with `visibility:hidden` (animatable, unlike
                // `display:none`), and without it every one of them paints on top of the page.
                cs.visibility = m.visibility;
                // `mask-image` is likewise not exposed by Stylo's servo build. Without it every icon
                // (an empty span with a background-color shaped by a mask) paints as a black square.
                cs.mask_image = m.mask_image.clone();
                if cs.mask_image.is_none() {
                    cs.mask_image = m
                        .mask_image_var
                        .as_deref()
                        .and_then(|v| resolve_vars(v, &cs.custom_properties, 0))
                        .and_then(|v| crate::first_css_url(&v));
                }
                // `background-image` (url + gradients), `text-decoration`, and `list-style` are taken
                // from MinimalCascade for the same reason as `visibility`: Stylo's servo build models
                // them as generic image/keyword types we would have to reimplement to consume. Dropping
                // them was not cosmetic — a gradient hero, an underlined link and a bulleted list are
                // three of the most common things on a web page, and all three rendered as nothing.
                cs.background_images = recovered_backgrounds(&m, &cs.custom_properties);
                cs.background_size = m.background_size;
                cs.svg_fill = m.svg_fill.clone();
                // `background-position` recovered from MinimalCascade so the shipping path places a sprite/
                // logo where the design put it (Stylo's servo build models it as a generic `Position`).
                cs.background_position = m.background_position;
                // `border-style` recovered from MinimalCascade so the shipping path renders dashed/dotted/
                // double borders (drop-zones, dividers, ticket cards) instead of solid.
                cs.border_style = m.border_style;
                // `text-shadow` recovered from MinimalCascade (inherited there) so the shipping path paints
                // the shadow behind hero/heading text — Stylo's servo build models it as a generic list.
                cs.text_shadow = m.text_shadow;
                // `background-clip: text` (Stylo's servo build does not model the `text` value).
                cs.background_clip_text = m.background_clip_text;
                cs.text_clip_color = m.text_clip_color;
                // `object-fit` recovered from MinimalCascade like the rest of this block, so the shipping
                // Stylo path renders it too: a card grid's `object-fit:cover` thumbnails must not distort.
                cs.object_fit = m.object_fit;
                // `object-position` recovered from MinimalCascade alongside `object-fit` so the shipping
                // path positions a cropped image's subject (Stylo's servo build models it as a
                // `Position` we'd otherwise map by hand).
                cs.object_position = m.object_position;
                // `text-transform` recovered from MinimalCascade (inherited there) so the shipping path
                // renders uppercase nav/buttons — Stylo's servo build models it as a bitflags type.
                cs.text_transform = m.text_transform;
                // `text-overflow` recovered from MinimalCascade so the shipping path truncates clipped
                // single-line titles/labels with `…` (Stylo's servo build models it as a two-value enum).
                cs.text_overflow = m.text_overflow;
                // `-webkit-line-clamp` recovered from MinimalCascade: it is `engine="gecko"` in stylo
                // 0.19, so the servo build never parses it — without this the shipping path shows every
                // line of a clamped card/excerpt instead of N + `…`.
                cs.line_clamp = m.line_clamp;
                // ⚠ **And the DISPLAY that switches that clamp on is dropped by the same build**, which
                // is what made the line above a dead letter on the sites it was written for.
                // `display:-webkit-box` / `-webkit-inline-box` are `#[cfg(feature = "gecko")]` in stylo
                // 0.19's display parser, so the servo build rejects the whole declaration and a clamped
                // `<span>` stays `inline` — the clamp only ever runs on a block, so every card excerpt
                // showed all of its lines. Measured vs live Chromium on a 200px card, `line-height:20px`,
                // `-webkit-line-clamp:2`: Chrome `200×40`, ours `195×57`.
                //
                // The MARKER, not `m.display`, is what is read here: display is a property Stylo
                // resolves correctly, and copying the MinimalCascade's answer wholesale would hand the
                // shipping path the weaker cascade's opinion on every element (the two-cascades trap).
                if let Some(d) = m.legacy_webkit_box {
                    cs.display = d;
                }
                // `overflow-wrap`/`word-wrap` and `word-break` recovered from MinimalCascade so the
                // shipping path also breaks long unbreakable tokens (a URL in a narrow column) instead
                // of letting them overflow. Stylo's servo build models these as keyword enums we don't
                // consume directly.
                cs.overflow_wrap = m.overflow_wrap;
                // `scroll-snap-type`/`scroll-snap-align` recovered from MinimalCascade for the same
                // reason as the properties above: Stylo's servo build models them as typed values we do
                // not consume, and the shipping path needs the axis and the alignment as plain keywords
                // to decide where a scroll lands.
                cs.scroll_snap_type = m.scroll_snap_type;
                cs.scroll_snap_align = m.scroll_snap_align;
                // `scrollbar-width`/`scrollbar-color` recovered from MinimalCascade: both are
                // `engine="gecko"` in stylo 0.19 and never reach the servo build's computed values, so the
                // CSSOM would otherwise report `undefined` for the scrollbar-theming a dark-mode page sets.
                cs.scrollbar_width = m.scrollbar_width;
                cs.scrollbar_color = m.scrollbar_color;
                // `scrollbar-gutter` is the third of the same family and the only one of them that
                // moves a BOX: `stable` narrows the content box of every scroll container (and of
                // the viewport, via the root element) whether or not a scrollbar is shown.
                cs.scrollbar_gutter = m.scrollbar_gutter;
                cs.word_break = m.word_break;
                // `line-break` for the same reason as `word-break` beside it: stylo 0.19's servo
                // build carries it as a keyword enum we do not consume, so without this recovery the
                // shipping cascade renders every `line-break: strict` page as `normal` — and, worse,
                // reports `undefined` for a property the CSSOM is asked for.
                cs.line_break = m.line_break;
                // `direction` likewise: the bidi base level decides ORDER, and Stylo's servo build
                // does not surface it in a form we consume, so the shipping path would otherwise
                // render every RTL paragraph LTR-ordered.
                cs.direction = m.direction;
                // ⚠⚠⚠ **`letter-spacing`/`word-spacing` ARE NO LONGER RECOVERED HERE, AND MUST NOT
                // BE RESTORED (t1371).** They were, "because Stylo's servo build exposes them as a
                // `Spacing<Length>` we'd otherwise map by hand" — and the mapping is four lines
                // (`stylo_map::lp_px`), while the cost of not writing them was every FONT-RELATIVE
                // UNIT. `MinimalCascade` resolves the length through `values::dimension_to_px`,
                // which maps `"em" | "rem"` to the SAME arm and returns `None` for `ch`/`ex` — and
                // for these two properties `None` reads as ZERO SPACING, i.e. a dropped declaration
                // that is indistinguishable from `normal`. Chrome-measured, 20px monospace:
                // `.15ch` 241 → 277, `.2ex` 241 → 285, `.1rem` 281 → 273, and `.1em` after a
                // `font:` shorthand 273 → 281.
                // `tab-size` for the same reason: stylo 0.19's servo build carries it as a
                // `NonNegative<LengthOrNumber>` we do not map, so without this recovery the shipping
                // cascade would render every `<pre>` at the initial 8 regardless of what the page
                // asked for — and 4 is what most syntax-highlighting themes set.
                cs.tab_size = m.tab_size;
                cs.background_repeat = m.background_repeat;
                // `box-shadow`: stylo_map already fills this from Stylo's own computed value (richer
                // selector matching), so only fall back to MinimalCascade's parse when Stylo left it
                // empty — never overwrite a shadow Stylo already resolved.
                if cs.box_shadows.is_empty() {
                    cs.box_shadows = m.box_shadows.clone();
                }
                cs.text_decoration = m.text_decoration;
                cs.list_style_type = m.list_style_type;
                cs.list_style_inside = m.list_style_inside;
                // A generated box's decoration needs the same recovery (W7.H5.4): a gradient scrim
                // or a masked icon on a `::before` was computed and then dropped.
                for (p, mp) in [(&mut cs.before, &m.before), (&mut cs.after, &m.after)] {
                    if let (Some(p), Some(mp)) = (p, mp) {
                        p.visibility = mp.visibility;
                        p.mask_image = mp.mask_image.clone();
                        if p.mask_image.is_none() {
                            p.mask_image = mp
                                .mask_image_var
                                .as_deref()
                                .and_then(|v| resolve_vars(v, &p.custom_properties, 0))
                                .and_then(|v| crate::first_css_url(&v));
                        }
                        p.background_images = recovered_backgrounds(mp, &p.custom_properties);
                        p.background_size = mp.background_size;
                        p.background_position = mp.background_position;
                        p.background_repeat = mp.background_repeat;
                        p.border_style = mp.border_style;
                    }
                }
            }
            // Resolve logical `text-align: start`/`end` to physical now that `direction` is final — layout
            // only understands left/center/right/justify. Done here, per node, because direction was just
            // recovered above; in LTR `start`→left (no change), in RTL `start`→right, which is what an
            // unstyled Arabic/Hebrew/Persian paragraph (initial value `start`) must do. Runs even when the
            // node had no MinimalCascade entry, so `Start`/`End` never leak to layout.
            cs.text_align = cs
                .text_align
                .resolve_physical(cs.direction == crate::Direction::Rtl);
            let f = post_flags(cs);
            flags |= f;
            rec_new.insert(*node, (src, m_arc.cloned(), slot.clone(), f));
        }
    });
    // Nodes gone since last pass: drop their entries (ids carry a generation, so a stale one never matches).
    if rec_new.len() > map.len() {
        rec_new.retain(|k, _| map.contains_key(k));
    }
    let _ = _recover_guard;

    // CSS `opacity` forms a group: it applies to the whole SUBTREE. Fold each element's own opacity
    // with its ancestors' so every box carries an *effective* opacity and paint needs no ancestor
    // context. Walk the flat tree (shadow content included) in preorder.
    // MANUK_NO_POST_LEAN=1: each of the two scans its whole map again (the red mutant).
    let flags = (!crate::incr::env_on("MANUK_NO_POST_LEAN")).then_some(flags);
    let fold_new = fold_effective_opacity(dom, map, fold_prev, flags.map(|f| f & 1 != 0));
    apply_legacy_block_align(dom, map, flags.map(|f| f & 2 != 0));

    // **Shadow trees.** The walk above is over the *node* tree, and a shadow root is deliberately
    // not a child of its host — so shadow content never got a style here. Layout walks the **flat**
    // tree (`flat_children`: shadow content + slot assignment), so those nodes MUST have styles or
    // it panics on the lookup. `MinimalCascade` already implements the N4 flat-tree cascade with
    // tree-scoped matching (a shadow root's own `<style>` applies only inside it), so adopt its
    // result for every node Stylo's walk missed. Document nodes keep Stylo's (richer) cascade;
    // only shadow content falls back. Giving Stylo a scoped flat-tree walk is the follow-on.
    // USABLE.1.b…c.c: in a document that has never had a shadow root the only node this adds is the
    // handful the walk skips (the document node), so the last pass's list is the whole answer — walking
    // all 31k `minimal` entries and hashing each was ~0.7 ms of every warm pass.
    // MANUK_NO_FILL_MEMO=1 turns it off (the red mutant).
    let shadow_now = dom.shadow_attaches();
    let mut filled: Vec<NodeId> = Vec::new();
    match fill_prev {
        Some((nodes, was))
            if *was == 0 && shadow_now == 0 && !crate::incr::env_on("MANUK_NO_FILL_MEMO") =>
        {
            for n in nodes {
                if let Some(m) = minimal.get(n) {
                    if let std::collections::hash_map::Entry::Vacant(e) = map.entry(*n) {
                        e.insert(m.clone());
                    }
                    filled.push(*n);
                }
            }
        }
        _ => {
            for (node, m) in minimal.iter() {
                if let std::collections::hash_map::Entry::Vacant(e) = map.entry(*node) {
                    e.insert(m.clone());
                    filled.push(*node);
                }
            }
        }
    }
    (rec_new, fold_new, has_new, (filled, shadow_now))
}

/// What `finish_passes`' property recovery did last pass, per node: `(style going in, MinimalCascade
/// entry, style coming out)`. Holding the `Arc`s keeps their addresses from being reused, so a pointer
/// comparison next pass is a sound "nothing moved".
///
/// The fourth field (USABLE.1.b…c.c.b) is [`post_flags`] of the style coming out, so a warm pass learns
/// whether the opacity fold / legacy alignment have anything to do from the entries it already reads,
/// instead of each re-reading all ~32k styles to find out.
type RecMap = std::collections::HashMap<
    NodeId,
    (
        std::sync::Arc<crate::ComputedStyle>,
        Option<std::sync::Arc<crate::ComputedStyle>>,
        std::sync::Arc<crate::ComputedStyle>,
        u8,
    ),
    std::hash::BuildHasherDefault<IdHasher>,
>;

/// A `NodeId` is already a well-spread integer; SipHash on a 32k-entry per-pass map was a third of the recovery stage.
#[derive(Default)]
struct IdHasher(u64);
impl std::hash::Hasher for IdHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, b: &[u8]) {
        for &x in b {
            self.0 = (self.0 ^ x as u64).wrapping_mul(0x100_0000_01b3);
        }
    }
    fn write_u64(&mut self, v: u64) {
        self.0 = (v ^ (v >> 32)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

/// What the opacity fold did last pass, per node whose style it had to change: `(style going in,
/// parent's effective opacity, style coming out)`. Holding the `Arc`s keeps their addresses from being
/// reused, so a pointer comparison next pass is a sound "same input, same output".
type FoldMemo = std::collections::HashMap<
    NodeId,
    (
        std::sync::Arc<crate::ComputedStyle>,
        u32,
        std::sync::Arc<crate::ComputedStyle>,
    ),
>;

/// Deep copies the opacity fold has made on this thread (test probe for the memo).
thread_local! {
    static FOLD_COPIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[doc(hidden)]
pub fn fold_copies_for_test() -> usize {
    FOLD_COPIES.with(|c| c.get())
}

/// Multiply each element's own `opacity` by its ancestors' (CSS opacity applies to the subtree).
/// Under a translucent ancestor EVERY style changes, so without a memo each pass deep-copies the whole
/// subtree's styles (apnews: ~15% of main-thread samples). A node whose input `Arc` and parent opacity
/// are unchanged gets last pass's output `Arc` back.
/// USABLE.1.b…b.a.a.a: the flat children of `node` without the per-node `Vec` `Dom::flat_children`
/// allocates. With no shadow root anywhere in the document the flat tree IS the node tree (an
/// unassigned `<slot>` falls back to its own children), so the plain sibling iterator is exact; the
/// `Vec` path stays for documents that have shadow content.
enum FlatKids<'a> {
    Plain(manuk_dom::Children<'a>),
    Flat(std::vec::IntoIter<NodeId>),
}
impl Iterator for FlatKids<'_> {
    type Item = NodeId;
    fn next(&mut self) -> Option<NodeId> {
        match self {
            FlatKids::Plain(c) => c.next(),
            FlatKids::Flat(v) => v.next(),
        }
    }
}
fn flat_kids(dom: &Dom, node: NodeId, plain: bool) -> FlatKids<'_> {
    if plain {
        FlatKids::Plain(dom.children(node))
    } else {
        FlatKids::Flat(dom.flat_children(node).into_iter())
    }
}

/// `any` is the answer to "does some style have `opacity != 1`?" when the caller already knows it.
fn fold_effective_opacity(
    dom: &Dom,
    map: &mut StyleMap,
    prev: Option<&FoldMemo>,
    any: Option<bool>,
) -> FoldMemo {
    fn walk(
        dom: &Dom,
        node: NodeId,
        parent: f32,
        map: &mut StyleMap,
        prev: Option<&FoldMemo>,
        new: &mut FoldMemo,
        plain: bool,
    ) {
        // Clone the (shared) style only when the fold changes something: with `parent == 1.0` and an
        // opacity already in 0..=1 it is the identity, which is nearly every element of a page.
        let eff = match map.get_mut(&node) {
            Some(slot) => {
                let folded = (slot.opacity * parent).clamp(0.0, 1.0);
                if folded != slot.opacity || folded.is_nan() {
                    let hit = prev.and_then(|p| p.get(&node)).filter(|(i, par, _)| {
                        std::sync::Arc::ptr_eq(i, slot) && *par == parent.to_bits()
                    });
                    if let Some((i, par, out)) = hit {
                        *slot = out.clone();
                        new.insert(node, (i.clone(), *par, out.clone()));
                    } else {
                        let input = slot.clone();
                        FOLD_COPIES.with(|c| c.set(c.get() + 1));
                        std::sync::Arc::make_mut(slot).opacity = folded;
                        new.insert(node, (input, parent.to_bits(), slot.clone()));
                    }
                }
                folded
            }
            None => parent,
        };
        for k in flat_kids(dom, node, plain) {
            walk(dom, k, eff, map, prev, new, plain);
        }
    }
    let mut new = FoldMemo::new();
    // Identity unless some style has an opacity other than exactly 1 (NaN included): the walk only
    // ever rewrites a slot where `slot.opacity * parent` differs from `slot.opacity`, and `parent` is
    // 1.0 until an opacity != 1 is met.
    if !any.unwrap_or_else(|| map.values().any(|c| c.opacity != 1.0)) {
        return new;
    }
    let plain = dom.all_shadow_roots().is_empty();
    walk(dom, dom.root(), 1.0, map, prev, &mut new, plain);
    new
}

/// ⭐ **HTML's LEGACY ALIGNMENT ALIGNS BLOCK-LEVEL CHILDREN, WHICH IS THE ONLY REASON `<center>`
/// CENTRES A TABLE** — and it is the half of `-webkit-center` that CSS's own `text-align: center`
/// does not have. Chrome (`LayoutBoxModelObject::ComputeMarginsForDirection`, "Case One") reads it
/// off the CONTAINING BLOCK's computed `text-align`:
///
/// > *"if both margins are auto and the child is narrower … **or** neither margin is auto and the
/// > container's `text-align` is `-webkit-center`, centre the box."*
///
/// Measured against headless Chrome at 1200px, a 50px block and a `width=100` table:
///
/// ```text
///                                          Chrome x   before   after
///   <center><div width:50px>                 575         8      575
///   <center><table width=100>                550         ~      550   (the old <center> hack)
///   <div align=center><div width:50px>       575         8      575
///   <div align=center><table width=100>      550         8      550
///   <div style="text-align:center"><div>       8         8        8   CONTROL — CSS `center`
///                                                                     does NOT move a block
/// ```
///
/// The CONTROL row is the one that makes this a legacy-keyword rule rather than a `text-align`
/// rule: `g_anon_block_inherits`'s `#k2` asserts that a real `text-align: center` leaves its block
/// child at x=0, and that assertion must keep holding — which it does, because
/// [`TextAlign::legacy_block_align`] answers `None` for every CSS value.
///
/// ⚠ **Expressed as `margin: auto`, which is why it must run over the tree and not per element.**
/// The condition lives on the PARENT's computed style, so this is the same shape as
/// `fold_effective_opacity` above: a preorder walk with the parent's value in hand. Written as a
/// per-element rule it would have had to re-derive the parent's alignment from the DOM, which is
/// exactly the `<center>`-tag-sniffing hack this replaces (and which could only ever see one of
/// the four ways HTML spells the legacy alignment).
/// `any`: whether some style has a legacy alignment, when the caller already knows it.
fn apply_legacy_block_align(dom: &Dom, map: &mut StyleMap, any: Option<bool>) {
    fn walk(
        dom: &Dom,
        node: NodeId,
        parent_align: Option<crate::TextAlign>,
        map: &mut StyleMap,
        plain: bool,
    ) {
        let mut own = None;
        // Only a parent with a legacy alignment can change this node, so clone the (shared) style
        // for writing only then; every other node is read through the shared Arc.
        let writes = matches!(
            parent_align,
            Some(crate::TextAlign::Center) | Some(crate::TextAlign::Right)
        );
        if let Some(slot) = map.get_mut(&node) {
            own = slot.text_align.legacy_block_align();
            if !writes {
                for k in flat_kids(dom, node, plain) {
                    walk(dom, k, own, map, plain);
                }
                return;
            }
            let cs = std::sync::Arc::make_mut(slot);
            // A block-level, in-flow box is what the legacy alignment moves. A float, an
            // absolutely-positioned box and an inline are all placed by other rules, and an
            // author's own `auto` margin must not be overwritten with a physical one.
            let in_flow = matches!(
                cs.position,
                crate::Position::Static | crate::Position::Relative
            ) && cs.float == crate::Float::None;
            let block_level = matches!(
                cs.display,
                crate::Display::Block
                    | crate::Display::Table
                    | crate::Display::Flex
                    | crate::Display::Grid
                    | crate::Display::FlowRoot
            );
            if in_flow && block_level {
                match parent_align {
                    Some(crate::TextAlign::Center) => {
                        if cs.margin.left != crate::Dim::Auto && cs.margin.right != crate::Dim::Auto
                        {
                            cs.margin.left = crate::Dim::Auto;
                            cs.margin.right = crate::Dim::Auto;
                        }
                    }
                    // `-webkit-right` in an LTR container pushes the box to the END edge: one auto
                    // margin, on the start side. (`-webkit-left` is the default placement and needs
                    // no declaration at all — which is why it has no arm here rather than an empty
                    // one that looks like an oversight.)
                    Some(crate::TextAlign::Right) => {
                        if cs.margin.left != crate::Dim::Auto && cs.margin.right != crate::Dim::Auto
                        {
                            cs.margin.left = crate::Dim::Auto;
                        }
                    }
                    _ => {}
                }
            }
        }
        for k in flat_kids(dom, node, plain) {
            walk(dom, k, own, map, plain);
        }
    }
    // Only a parent with a legacy alignment changes a child, so with none in the map the walk is a no-op.
    if !any.unwrap_or_else(|| {
        map.values()
            .any(|c| c.text_align.legacy_block_align().is_some())
    }) {
        return;
    }
    let plain = dom.all_shadow_roots().is_empty();
    walk(dom, dom.root(), None, map, plain);
}

/// Apply HTML presentational hints that Stylo's cascade doesn't see (our `TElement` wall
/// doesn't synthesize them): replaced-element `width`/`height` attributes and the legacy
/// colour/size attributes. Applied only where the property is still at its initial, so real author
/// CSS wins (presentational hints are lower priority than author rules).
///
/// ⚠⚠⚠ **A cell's 1px padding is NOT here, and must never come back.** It used to be, guarded on
/// `padding == 0` — and *nothing* can be guarded that way, because 0 **IS** the initial value of
/// `padding`. So `td { padding: 0 }` (which is Tailwind's preflight, Normalize, and every
/// hand-rolled `* { padding: 0 }` reset since 2004) computed to 0 through the cascade exactly as the
/// author wrote it, and this function then put the UA 1px straight back — silently reinstating, for
/// table cells only, the very bug the t556 origin fix had removed for every other element. Each
/// cell came out 2px too wide and 2px too tall, so every row was 2px tall and every row below it
/// 2px lower: measured against live Chromium, a reset cell read `43×20` in Chrome and `45×22` here.
/// The default now comes from the ONE place that can express it without guessing — the UA-origin
/// sheet (`td, th { padding: 1px }` in `UA_CSS`), where an author reset legitimately outranks it.
fn apply_presentational_hints(dom: &Dom, node: NodeId, s: &mut crate::ComputedStyle) {
    let Some(el) = dom.element(node) else {
        return;
    };
    let tag = dom.tag_name(node).unwrap_or("");
    // Legacy presentational colour attributes — still load-bearing (Hacker News's whole identity
    // is `bgcolor` on <table>/<td>). Applied only where author CSS left the property initial.
    if s.background_color.is_none() {
        if let Some(c) = el.attr("bgcolor").and_then(crate::values::parse_color) {
            s.background_color = Some(c);
        }
    }
    if let Some(c) = el.attr("text").and_then(crate::values::parse_color) {
        s.color = c;
    }
    // ⚠⚠⚠ **THE SECOND COPY OF THE POST-CASCADE DIMENSION PASS LIVED HERE, AND `iframe` WAS IN
    // BOTH LISTS — SO t1026's FIX CHANGED NOTHING FOR `<iframe>`.** The block read
    //
    // ```rust
    //   if matches!(tag, "table"|"td"|"th"|"col"|"colgroup"|"iframe"|"hr"|"pre") {
    //       if s.width  == Dim::Auto { s.width  = el.attr("width")…; }
    //       if s.height == Dim::Auto { s.height = el.attr("height")…; }
    //   }
    // ```
    //
    // Same shape, same defect, one tag overlapping the set t1026 moved to a real cascade origin —
    // and the overlap is what made the previous tick a no-op where it mattered most:
    // `<iframe width=200 height=100 style="height:auto">` is Chrome **200×150** and was **200×100**
    // here *after* the origin was fixed, because this pass ran afterwards and overwrote the author's
    // `auto` all over again. **`one rule, N implementations` is how this project loses a fix**, and
    // the way to find the second implementation was to measure the tag the first fix claimed to
    // cover rather than to re-read the diff.
    //
    // The tags are now merged into `presentational_hint_block`'s list, so there is ONE producer of
    // dimension-attribute declarations at ONE origin. `<table width="85%">` (Hacker News's whole
    // identity) keeps working — a hint still fills a genuinely absent width; what it can no longer
    // do is beat a width the author wrote.
    // `<table cellspacing>` / `<table cellpadding>` — the separated-borders model's two knobs.
    if tag == "table" {
        // ⚠⚠⚠ **`cellspacing` IS THE SHORTHAND — IT SETS BOTH AXES, AND THIS SET ONE.**
        // `border-spacing` is stored here as two fields because it takes two values, and the UA
        // sheet's `table { border-spacing: 2px }` (line ~588) writes BOTH. This hint then wrote
        // only the horizontal one, so `cellspacing="0"` — which every legacy table-based page in
        // existence carries — left **2px of VERTICAL spacing between every row**, while the
        // horizontal axis it did set came out exactly right. A table is many rows tall, so the
        // error is per-row and it accumulates down the page.
        //
        // Chrome-measured, three rows of a 10px block, `cellspacing="0" cellpadding="0"`:
        //
        // ```text
        //                                    Chrome        before
        //   table height                     30            38      ← 2px × 4 gaps
        //   row tops                         0, 10, 20     2, 14, 26
        //   two cells in ONE row, width      40            40      ← the axis that WAS set
        //   the same table via CSS
        //     `border-spacing: 0`            30            30      ← CONTROL: the property works
        // ```
        //
        // The CSS control is what makes this a hint bug rather than a table-layout bug, and the
        // two-cells row is what makes it the FORGOTTEN AXIS rather than a dead code path — half of
        // it was working, which is why it read as "cellspacing is supported".
        //
        // ⭐ On `news.ycombinator.com` this is 6px per story (a story is three rows) across 30
        // stories: `#hnmain` measured 1377px tall against Chrome's 1163, with the WIDTH already
        // exact. That is the render burndown's #1 family — a small per-element geometry error
        // laundered into a `dy` cascade — arriving through the table path.
        //
        // ⚠ The declaration now lives in `presentational_hint_block`, at hint ORIGIN, which is
        // what also makes it lose to an author's `border-spacing` — see the note there. Nothing is
        // written onto the computed style here any more.
        // `table align="center"` centres the TABLE ITSELF — HTML maps it to `margin-inline: auto`,
        // not to a `text-align`, which is why it survives the table's own reset of the legacy
        // keywords. (Its `left`/`right` siblings map to `float` and are not implemented; see NEXT.)
        //
        // ⚠ **The `<center>` half of this test is GONE and must not come back.** It read the PARENT
        // TAG — so it saw `<center><table>` and none of the other three ways HTML spells the same
        // alignment (`<div align=center>`, `<p align=center>`, an inherited `-moz-center`), and it
        // could only ever move a `<table>`, never the `<div>` beside it. It is now
        // `apply_legacy_block_align`, driven by the parent's computed `text-align`, which is where
        // Chrome reads it from.
        let centered = el
            .attr("align")
            .is_some_and(|a| a.eq_ignore_ascii_case("center"));
        if centered && s.margin.left == crate::Dim::Px(0.0) && s.margin.right == crate::Dim::Px(0.0)
        {
            s.margin.left = crate::Dim::Auto;
            s.margin.right = crate::Dim::Auto;
        }
    }
    // `cellpadding` lives on the table but pads the CELLS — and it, too, is a DECLARATION at hint
    // origin now (`presentational_hint_block`), not a value assigned after the cascade has run.
    // Assigning here beat an author's `padding` in both of its forms; see the note there.
    // A form control has an INTRINSIC size — the browser's, not the content's. A text field is
    // `size` characters wide (20 by default), and a checkbox is a 13px square. Sized from their
    // content instead, a text field collapses to the width of its value ("hi" → 12px) and a
    // checkbox, having no content at all, disappears entirely.
    if tag == "input" {
        let ty = el.attr("type").unwrap_or("text").to_ascii_lowercase();
        match ty.as_str() {
            "checkbox" | "radio" => {
                if s.width == crate::Dim::Auto && !s.width_stretch {
                    s.width = crate::Dim::Px(13.0);
                }
                if s.height == crate::Dim::Auto {
                    s.height = crate::Dim::Px(13.0);
                }
            }
            "hidden" | "submit" | "reset" | "button" | "image" | "file" | "range" | "color" => {}
            // Text-like: `size` characters wide, PLUS a constant — and the constant is not a fudge
            // factor, it is most of the box on a short field. Measured against headless Chrome on
            // `/tmp/ctl.html` (`font: 16px sans-serif` on the body, so the control font is the UA's):
            //
            //   size= 1   Chrome  53px border box        size=20   Chrome 205px
            //   size= 5   Chrome  85px                   size=40   Chrome 365px
            //
            // The slope is exactly 8.0px/char and the intercept is 45px border box — **37px of
            // content** once this UA sheet's `padding:1px 2px` + `2px` border are removed. Blink
            // derives that intercept from the face (`maxCharWidth - avgCharWidth`, plus room for the
            // caret); we take the number it arrives at.
            //
            // ⚠⚠⚠ **THE INTERCEPT IS 2.75, NOT 2.925, AND THE DIFFERENCE IS THE BORDER THIS SHEET
            // USED TO GET WRONG (t1043).** `2.925·fs + 6` (1px border) and `2.75·fs + 8` (2px, which
            // is Chrome's) are the same number at fs ≈ 13.3 and at no other font size — so every row
            // ever measured here, all four of them at the UA font, agreed with both models. At
            // `font-size: 20px` they part: Chrome 303, the old pair 305. **A constant fitted at one
            // point cannot tell you which of two models it fits**, and the second point costs one
            // fixture row. Both models re-checked at fs=20, size=5: Chrome 123, new 123, old 125.
            //
            // ⚠ **The comment this replaces asserted `size=20 → ~173px` was "the same approximation
            // Chrome's own default ends up at". Chrome ends up at 205.** Nobody had put the two side
            // by side, so every default-width text field on the web was 26px too narrow here — and a
            // text field's width is a container's width one level up.
            //
            // Both terms scale with the control's own `font-size`, so an author who sets one gets a
            // proportional box rather than a box calibrated for a font it is not using.
            _ => {
                // A UA intrinsic width is a DEFAULT, so an author declaration outranks it — and
                // `width: stretch` is a declaration that merely *looks* absent (`Dim::Auto`). Same
                // guard as the dimension attributes below: without it a `width:stretch` text field
                // stays 173px wide instead of filling its form row.
                // `field-sizing: content` (Baseline June 2026) stands the UA intrinsic width
                // down entirely: the control sizes from its content, like any other box.
                if s.width == crate::Dim::Auto && !s.width_stretch && !s.field_sizing_content {
                    let cols = el
                        .attr("size")
                        .and_then(|v| v.trim().parse::<f32>().ok())
                        .filter(|n| *n > 0.0)
                        .unwrap_or(20.0);
                    s.width = crate::Dim::Px(s.font_size * (cols * 0.6 + 2.75));
                }
            }
        }
    }
    if tag == "textarea" && !s.field_sizing_content {
        // `cols` — same 0.6em/char slope as `<input>`, but a DIFFERENT intercept: Chrome gives a
        // default `<textarea>` 182px border box and a `cols="10"` one 102px, i.e. 8.0px/char with a
        // 22px border-box intercept (16px of content) against the text field's 45. A textarea has no
        // caret-scroll allowance to reserve; a single shared constant would be wrong for one of them.
        if s.width == crate::Dim::Auto && !s.width_stretch {
            let cols = el
                .attr("cols")
                .and_then(|v| v.trim().parse::<f32>().ok())
                .filter(|n| *n > 0.0)
                .unwrap_or(20.0);
            s.width = crate::Dim::Px(s.font_size * (cols * 0.6 + 1.2));
        }
        // ── **`rows` WAS NOT READ AT ALL, SO EVERY `<textarea>` ON THE WEB WAS ONE LINE TALL.**
        //
        // The width half of this control has been honoured since it was written; the height half was
        // never implemented, so an empty textarea sized to its (empty) content and came out 22px
        // against Chrome's 36. Measured: Chrome `rows=1` → 21px border box, no `rows` → 36, `rows=2`
        // → 36, `rows=3` → 51. That is `rows × line-height` of content, with the default **2** the
        // HTML spec names — a slope of 15px/row at the UA control font, and 15/13.333 is `1.125`.
        //
        // Every comment box, contact form and review field on the web is affected, and the error is
        // not confined to the control: a box one line short pulls everything below it up the page,
        // which is the `dy` term the render burndown ranks first.
        //
        // ⚠ `line-height: normal` cannot be resolved here — it is the FACE's ascent+descent+lineGap
        // and the metrics live in the text layer, which this function has no handle on. The 1.125
        // factor is Chrome's own ratio at the control font, and it sizes the BOX only: the lines
        // drawn inside it still come from real font metrics. An authored `line-height` is used
        // directly, because then there is nothing to approximate.
        if s.height == crate::Dim::Auto && !s.height_stretch {
            let rows = el
                .attr("rows")
                .and_then(|v| v.trim().parse::<f32>().ok())
                .filter(|n| *n > 0.0)
                .unwrap_or(2.0);
            let lh = if s.line_height_normal {
                s.font_size * 1.125
            } else {
                s.line_height
            };
            // ⚠⚠⚠ **THE `+ 2` THAT USED TO BE HERE WAS THE MISSING VERTICAL PADDING WEARING A
            // HEIGHT'S CLOTHES, AND ITS OWN COMMENT NAMED THE WRONG REASON (t1043).** It read
            // *"Chrome's inner editor sits 1px clear of the top and bottom … written here rather
            // than as UA padding on purpose — `getComputedStyle(el).padding` must keep reporting
            // `1px 2px`."* **Chrome answers `2px` for a `<textarea>`** — the `1px 2px` belongs to
            // `<input>`, and the shared rule had handed it to both. So the addend was a
            // compensation for a defect one rule above it: the two cancelled on every intrinsic row
            // (`rows=1` → 21, none → 36, `rows=3` → 51, all still exact) and left the box 2px short
            // the moment an author wrote their own height. `textarea { padding: 2px }` is now in the
            // sheet and this addend is gone; **a cancelling pair moves together or one row goes
            // red** — the third such pair this project has found.
            s.height = crate::Dim::Px(rows * lh);
        }
    }
    if matches!(
        tag,
        "img" | "canvas" | "video" | "svg" | "object" | "embed" | "iframe"
    ) {
        // Computed display stays `inline` — the spec's and Chrome's value for a replaced element
        // (the tick-380 oracle: 81 sites diverged on `<img>`, 80 on `<svg>`, because this used to
        // force `inline-block`). Layout lays an inline replaced box out ATOMICALLY — sized as a
        // block, flowed like a word — which is what the old mutation was standing in for.
        // ⚠⚠⚠ **THE WIDTH/HEIGHT HALF OF THIS BLOCK MOVED INTO THE CASCADE (t1026) — see
        // `presentational_hint_block`. What is left here is the RATIO half, which is not a
        // declaration and has no origin.**
        //
        // This is where `<img width="100" height="40" style="width:100%;height:auto">` — *the*
        // responsive-image idiom — came out **400×40 against Chrome's 400×160**, four times too
        // short, with every box below it sliding up. The code that did it read
        // `if s.height == Dim::Auto { s.height = attr }`, and the comment above it was already
        // right about the rule: *"a presentational hint is the LOWEST-priority source, so it may
        // only fill a genuinely absent width."* Two of the three ways to be wrong had been found and
        // patched — `width: stretch` and the intrinsic keywords both compute to `Dim::Auto` and were
        // excluded by flag.
        //
        // > **The third way cannot be patched from here at all: `auto` the author WROTE and `auto`
        // > nobody set are the same computed value.** A post-cascade pass has no origin, so it
        // > necessarily runs ABOVE author CSS, and the only declarations it can beat are the ones
        // > that compute to the initial value — which is exactly what `height: auto` is.
        //
        // Adding a fourth flag would have been the third patch to the same wrong shape. The hint is
        // now a real declaration at a real origin (`ORIGIN_PRES_HINT`, between user and author), so
        // *every* author declaration beats it, including ones nobody has thought of yet.
        // The dimension attributes are also an aspect-ratio hint (HTML §"dimension attributes":
        // `aspect-ratio: auto <width> / <height>`). Twin of the block in `apply_ua_defaults` —
        // see there for why the ratio, not the lengths, is the load-bearing half.
        if s.aspect_ratio.is_none() && !matches!(tag, "iframe" | "embed" | "object") {
            if let (Some(crate::Dim::Px(w)), Some(crate::Dim::Px(h))) = (
                el.attr("width").and_then(crate::parse_dimension_attr_dim),
                el.attr("height").and_then(crate::parse_dimension_attr_dim),
            ) {
                if w > 0.0 && h > 0.0 {
                    s.aspect_ratio = Some(w / h);
                }
            }
        }
        // ── **A `<canvas>`'s dimension attributes are its NATURAL SIZE, not its CSS width/height.**
        //
        // Every other tag in the presentational-hint set maps `width`/`height` to the dimension
        // *properties*; `canvas` maps them to the output BITMAP (HTML §"the canvas element"), which
        // is the element's natural size. It is a real distinction and Chrome shows it on one row:
        //
        // ```text
        //   <canvas w=40 h=20 style="width:100px">   100 x 50   ← the auto height follows the ratio
        //   <svg    w=40 h=20 style="width:100px">   100 x 20   ← the attribute IS the height
        // ```
        //
        // So it is filled HERE, as a natural size — into an `auto` axis only, marked
        // `*_is_natural` — and NOT in `presentational_hint_block`, which is the CSS-property
        // mapping. The mark is what lets a clamp on the other axis rewrite this number when a
        // specified one may not; see `ComputedStyle::width_is_natural`.
        if tag == "canvas" {
            if let (Some(crate::Dim::Px(w)), Some(crate::Dim::Px(h))) = (
                el.attr("width").and_then(crate::parse_dimension_attr_dim),
                el.attr("height").and_then(crate::parse_dimension_attr_dim),
            ) {
                if w > 0.0 && h > 0.0 {
                    crate::fill_natural_size(s, w, h);
                }
            }
        }
        // `viewBox` gives an `<svg>` an intrinsic RATIO (SVG2) even with no dimension attributes
        // at all — the icon/logo idiom. Measured Chrome (tick 391): `<svg viewBox="0 0 24 24">`
        // in a 400px block is 400×400 — auto width fills the containing block, height follows the
        // ratio. Layout consumes the ratio; this hint only surfaces it.
        if tag == "svg" && s.aspect_ratio.is_none() {
            if let Some(vb) = el.attr("viewBox").or_else(|| el.attr("viewbox")) {
                let n: Vec<f32> = vb
                    .split(|c: char| c == ',' || c.is_ascii_whitespace())
                    .filter(|t| !t.is_empty())
                    .filter_map(|t| t.parse().ok())
                    .collect();
                if n.len() == 4 && n[2] > 0.0 && n[3] > 0.0 {
                    s.aspect_ratio = Some(n[2] / n[3]);
                }
            }
        }
        // ⚠⚠⚠ **THE `<iframe>` 300×150 DEFAULT USED TO BE WRITTEN HERE, AS A COMPUTED VALUE, AND
        // THAT IS THE SAME ERROR CLASS t1026 DELETED ONE LINE UP — one step worse.** The block read
        //
        // ```rust
        //   if tag == "iframe" {
        //       if s.width  == Dim::Auto { s.width  = Dim::Px(300.0); }
        //       if s.height == Dim::Auto { s.height = Dim::Px(150.0); }
        //   }
        // ```
        //
        // The 300×150 is right (CSS-Images §4.4, the default object size) and its *place* was
        // wrong: it is a **USED value**, resolved when the box is laid out, not a computed one. By
        // turning `auto` into a definite length in the cascade it deleted the one fact every
        // downstream layout rule asks for, so four independent rules silently stopped applying to
        // `<iframe>` and to nothing else. Measured against Chrome (t1027 battery, 800px viewport):
        //
        // ```text
        //   flex item, align-items:stretch           chrome 300x360   was 300x150
        //   flex COLUMN item (cross axis is width)   chrome 400x150   was 300x150
        //   width:200px; aspect-ratio:2/1            chrome 200x100   was 200x150
        //   align-items:flex-start  (the CONTROL)    chrome 300x150       300x150  <- agreed by ACCIDENT
        // ```
        //
        // The control is the part worth keeping: a fixture that only asserts *"stretch does not
        // apply here"* passes for a box that can never stretch at all, so the negative row proved
        // nothing until the positive row next to it started failing.
        //
        // `layout::default_object_tag` already lists `iframe` and already writes 300 / 150 at used
        // size for `<svg>`, `<canvas>` and `<video>` — the machinery was there and iframe was the
        // one tag routed around it.
    }
}

/// Match `rules` against `el`, appending each winning `(specificity, order, block)` to
/// `winners`. Descends into `@media` blocks whose query [evaluates](MediaList::evaluate) true
/// against `device` (built from the real viewport in [`make_device`]) — this is what makes
/// responsive `@media (max-width: …)` rules apply. Nested `@media` recurse; other at-rules
/// (`@supports`, `@layer`, …) are skipped for now (their inner rules are not applied), matching
/// the prior flat behavior except that media rules now work.
#[allow(clippy::type_complexity)]

/// Part 22.3: full-document cascades per navigation. Counted, not assumed.
pub static CASCADES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Per-phase wall time inside one cascade, in nanoseconds. **Opt-in** via
/// `MANUK_CASCADE_PROFILE=1`, and off it costs one relaxed atomic read per phase and no clock
/// reads at all.
///
/// It exists because there was no way to answer "where did the 165 seconds go" from inside the
/// engine. `RULEINDEX` timed the index build and nothing timed the two things that turned out to
/// dominate. A cascade that can only be profiled from outside the process is one whose cost gets
/// attributed by guess — and the guesses were wrong twice before this was added.
#[derive(Default)]
struct Phases {
    flush_ns: u128,
    /// `to_computed_style` — the Stylo `ComputedValues` -> our `ComputedStyle` conversion, once per
    /// element. Split out from `element_ns` because it is a different organ: `element_ns` is
    /// *matching*, this is *materialising*, and the two have completely different fixes.
    computed_ns: u128,
    hints_ns: u128,
    recover_ns: u128,
    minimal_ns: u128,
    element_ns: u128,
    pseudo_ns: u128,
    has_ns: u128,
}

/// Whether phase profiling is on. Read from the environment ONCE.
fn profiling() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("MANUK_CASCADE_PROFILE").is_ok_and(|v| v != "0"))
}

/// A stopwatch that cannot panic. `std::time::Instant::now()` PANICS on `wasm32-unknown-unknown`
/// (no clock), which took down the whole browser demo's cascade for four months (G_DEMO_LIVE, W7.DEMO.1).
/// On wasm this reads 0: a measurement must never be able to break the thing it measures.
pub(crate) struct WallTimer(#[cfg(not(target_arch = "wasm32"))] std::time::Instant);
impl WallTimer {
    #[inline]
    pub(crate) fn start() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        return WallTimer(std::time::Instant::now());
        #[cfg(target_arch = "wasm32")]
        return WallTimer();
    }
    #[inline]
    pub(crate) fn elapsed_us(&self) -> u64 {
        #[cfg(not(target_arch = "wasm32"))]
        return self.0.elapsed().as_micros() as u64;
        #[cfg(target_arch = "wasm32")]
        return 0;
    }
}

/// Run `f`, adding its duration to `slot` when profiling is on.
///
/// ⚠ `Instant::now()` PANICS on `wasm32-unknown-unknown` — there is no clock there. One
/// debug-only timing line once took down the entire cascade in the browser demo, surfacing as
/// `RuntimeError: unreachable` from inside the wasm module. **A measurement must never be able to
/// break the thing it measures**, so the clock is behind both the target guard and the flag.
#[inline]
fn timed<T>(slot: &mut u128, f: impl FnOnce() -> T) -> T {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if profiling() {
            let t = std::time::Instant::now();
            let r = f();
            *slot += t.elapsed().as_nanos();
            return r;
        }
    }
    let _ = &mut *slot;
    f()
}

/// **A rule index — so an element only tests rules it could possibly match.**
///
/// `cascade_one_element` used to walk **every rule in every stylesheet, for every element**. We built
/// a full `Stylist` — with its bucketed `SelectorMap`, its rule hashes and its ancestor Bloom filter —
/// and then never used it for matching, borrowing only its `Device`. The cascade was therefore
/// O(elements × rules): on Wikipedia, 18,631 elements against thousands of rules, **339ms**, which is
/// ~18µs per element and about twenty times what it should cost.
///
/// (It also explains why implementing `TElement::each_class` changed nothing: the fast path it feeds
/// was never entered.)
///
/// This is the same trick `SelectorMap` plays, and the same one `MinimalCascade::build_index`
/// already played on the other cascade: file each rule under the **rightmost** simple selector that
/// must match — its id, else a class, else a tag — and at match time only look in the buckets that
/// this element could be in, plus the universal one. A `.reference` rule is never tested against a
/// `<div>` that has no classes.
///
/// Correctness is unchanged because the *matching* is unchanged: every candidate still goes through
/// `matches_selector`, and winners are still ordered by `(specificity, source order)`. The index only
/// removes candidates that could not have matched.
/// The author origin's rank in the cascade sort — see [`origin_rank`].
const ORIGIN_AUTHOR: u8 = 4;

/// `:host` and `::slotted()` declarations: an inner tree context, below the outer tree's author rules
/// and above presentational hints.
const ORIGIN_INNER_TREE: u8 = 3;

/// **Presentational hints — the origin between USER and AUTHOR (t1026).**
///
/// HTML's dimension attributes (`<img width="100" height="40">`) are not markup that sizes a box;
/// they are *declarations*, and CSS gives them an origin **below every author declaration**. Ours
/// used to be applied after the cascade had finished, which is structurally above it — see the
/// long note at the `apply_ua_defaults` site this replaced.
const ORIGIN_PRES_HINT: u8 = 2;

/// **The cascade's first sort criterion, as one number.**
///
/// CSS Cascade §6 orders declarations by *origin and importance* first and by *specificity* only
/// third. Our matcher merges the winners itself (`cascade_element`), so it needs the origin as a
/// sortable key — higher wins. `User` sits between the two because a user stylesheet outranks the
/// UA sheet and loses to the author's; we ship none today, but ranking it correctly costs nothing
/// and stops the next reader having to re-derive it. (Importance is resolved *inside* the merged
/// block by Stylo's `PropertyDeclarationBlock::push`, not here.)
fn origin_rank(origin: Origin) -> u8 {
    match origin {
        Origin::UserAgent => 0,
        Origin::User => 1,
        Origin::Author => ORIGIN_AUTHOR,
    }
}

struct RuleIndex {
    rules: Vec<IndexedRule>,
    by_id: std::collections::HashMap<String, Vec<u32>>,
    by_class: std::collections::HashMap<String, Vec<u32>>,
    by_tag: std::collections::HashMap<String, Vec<u32>>,
    universal: Vec<u32>,
    /// Per rule (parallel to `rules`): the ancestor [`crate::AncBloom`] bits a matching element's ancestors must
    /// carry (USABLE.1.b…b.a.a.a.a.b.a.a.a.a), found on first use.
    anc: std::cell::OnceCell<Vec<([u16; 4], u8)>>,
    /// **CASCADE LAYERS — the sort criterion between origin and specificity.** Named layers in the
    /// order they were first declared, so `@layer reset, theme;` fixes the order before either
    /// block appears (which is the whole point of the statement form). A layer's rank is its index
    /// here; anonymous `@layer { … }` blocks take a fresh rank each and are never looked up.
    layer_names: Vec<String>,
    /// The layer the walk is currently inside — `UNLAYERED` at the top level. Carried as state
    /// rather than as a ninth `add_rules` parameter: the walk is single-threaded and every
    /// recursion site would otherwise have to remember to thread it, which is exactly how the
    /// `origin_rank` argument got dropped on one path once already.
    cur_layer: u16,
    /// The next rank an anonymous layer takes. Anonymous layers are ordered among themselves and
    /// against named ones by declaration order, so they share the same counter space.
    next_layer: u16,
    /// The shadow root of the sheet the walk is inside (`None` = document), carried as state like
    /// `cur_layer`.
    cur_scope: Option<NodeId>,
}

/// Where one element sits among the shadow trees: what decides which rules may reach it.
#[derive(Clone, Copy, Default)]
struct TreeScope {
    /// The shadow root whose tree it is in.
    own: Option<NodeId>,
    /// The shadow root it hosts (reached by `:host`).
    hosted: Option<NodeId>,
    /// The shadow root holding the slot it is assigned to (reached by `::slotted()`).
    slotted_into: Option<NodeId>,
}

impl TreeScope {
    fn of(dom: &Dom, node: NodeId) -> Self {
        if dom.shadow_attaches() == 0 {
            return TreeScope::default();
        }
        TreeScope {
            own: dom.enclosing_shadow_root(node),
            hosted: dom.shadow_root(node),
            slotted_into: dom
                .assigned_slot(node)
                .and_then(|slot| dom.enclosing_shadow_root(slot)),
        }
    }
}

/// How a rule reaches an element. The two `shadow host` values are the host of the rule's tree.
#[derive(Clone, Copy)]
enum Reach {
    /// UA rules, and document rules on elements in no shadow tree.
    Document,
    /// A shadow sheet on an element of its own tree.
    Inside(Option<NodeId>),
    /// `:host` rules: the host is featureless, so only `:host` compounds can match it.
    Host(Option<NodeId>),
    /// `::slotted()` rules on a light-DOM element slotted into the tree.
    Slotted(Option<NodeId>),
}

impl Reach {
    /// Declarations from an inner tree context lose to the outer tree's normal ones and beat its
    /// `!important` ones (CSS Cascade 5 §6.1).
    fn from_inner_tree(self) -> bool {
        matches!(self, Reach::Host(_) | Reach::Slotted(_))
    }
}

/// The Cascade 5 tree-context gate: which rules may be tried against this element at all. A document
/// author rule does not cross into a shadow tree; a shadow rule stays in its tree except for `:host`
/// and `::slotted()`.
fn reach_of(
    dom: &Dom,
    at: &TreeScope,
    scope: Option<NodeId>,
    origin_rank: u8,
    sel: &selectors::parser::Selector<stylo::selector_parser::SelectorImpl>,
) -> Option<Reach> {
    let Some(root) = scope else {
        return (at.own.is_none() || origin_rank != ORIGIN_AUTHOR).then_some(Reach::Document);
    };
    if at.own == Some(root) {
        Some(Reach::Inside(dom.shadow_host(root)))
    } else if at.hosted == Some(root) {
        Some(Reach::Host(dom.shadow_host(root)))
    } else if at.slotted_into == Some(root) && sel.is_slotted() {
        Some(Reach::Slotted(dom.shadow_host(root)))
    } else {
        None
    }
}

fn matches_reached(
    sel: &selectors::parser::Selector<stylo::selector_parser::SelectorImpl>,
    el: &StyloElement<'_>,
    ctx: &mut MatchingContext<'_, stylo::selector_parser::SelectorImpl>,
    reach: Reach,
) -> bool {
    let (host, featureless) = match reach {
        Reach::Document => return matches_selector(sel, 0, None, el, ctx),
        Reach::Inside(h) | Reach::Slotted(h) => (h, false),
        Reach::Host(h) => (h, true),
    };
    let host = host.map(|h| StyloElement::new(el.dom, h, el.store));
    ctx.with_shadow_host(host, |ctx| {
        ctx.with_featureless(featureless, |ctx| matches_selector(sel, 0, None, el, ctx))
    })
}

/// **Unlayered author declarations BEAT layered ones, regardless of document order** (CSS Cascade 5
/// §6.4.4), which is the entire reason an author moves a component's styles into a layer: the layer
/// exists to LOSE to the page's own rules. Measured at t787 (audit #50) with layers flattened into
/// document order: `#h { width:100px }` then `@layer L { #h { width:333px } }` read Chrome **100**
/// and ours **333**.
///
/// So unlayered takes the TOP rank and layers count up from zero in declaration order (a later
/// layer beats an earlier one). Sorting ascending and merging in that order means the last block
/// merged wins, which is the convention the rest of this sort already uses.
const UNLAYERED: u16 = u16::MAX;

/// A layer's name as written, for identity only — `@layer a` reopened later is the SAME layer, and
/// two blocks must not take two ranks. Serialised through Stylo's own `ToCss` so a dotted sublayer
/// name (`@layer framework.base`) keeps the form the author wrote rather than one we invent.
fn layer_name_string(n: &stylo::stylesheets::layer_rule::LayerName) -> String {
    use style_traits::ToCss;
    n.to_css_string()
}

/// **The bucket a selector goes in: `(0,id) | (1,class) | (2,tag)`, most selective first.**
///
/// `sel.iter()` walks the RIGHTMOST compound — the one that must match THIS element; anything to
/// its left is an ancestor/sibling constraint checked afterwards. `*`, `:hover`, `[attr]` and
/// friends have no cheap key and return `None`, meaning "must be tried against everything", which
/// is what Stylo's own `SelectorMap` does too.
///
/// ⚠ **Shared by `RuleIndex` and `PseudoIndex` on purpose.** The pseudo path was a linear scan for
/// 1238 ticks precisely because bucketing was written once, for ordinary selectors, and the sibling
/// structure in the same file never got it; a second copy of this key is how the two would drift
/// apart again the first time one of them learned about attribute selectors.
fn bucket_key_of(
    sel: &selectors::parser::Selector<stylo::selector_parser::SelectorImpl>,
    qm: QuirksMode,
) -> Option<(u8, String)> {
    use selectors::parser::{Combinator, Component};
    let mut key: Option<(u8, String)> = None;
    let mut iter = sel.iter();
    loop {
        for comp in &mut iter {
            let cand = match comp {
                Component::ID(v) => Some((0u8, index_key(&v.to_string(), qm))),
                Component::Class(v) => Some((1u8, index_key(&v.to_string(), qm))),
                Component::LocalName(n) => Some((2u8, n.lower_name.to_string())),
                _ => None,
            };
            // Prefer the most selective key available: id > class > tag.
            if let Some(c) = cand {
                if key.as_ref().map(|k| c.0 < k.0).unwrap_or(true) {
                    key = Some(c);
                }
            }
        }
        // ⚠⚠⚠ **A PSEUDO-ELEMENT IS ITS OWN COMPOUND, AND IT IS THE RIGHTMOST ONE.** For
        // `.icon::before` the selector reads (right to left) `[PseudoElement(Before)]`, the
        // `PseudoElement` combinator, then `[Class(icon)]` — so `sel.iter()` alone yields ONLY the
        // pseudo and every pseudo rule keys to `None` and lands in the universal bucket. Measured
        // t1239 on `bhramarah.in`: `all=28 picked=28 univ=28` on every element, i.e. bucketing
        // narrowed *nothing* and `pseudo_ms` did not move. The SUBJECT compound — the part that
        // describes the element the pseudo hangs off — is one sequence further left, so step over
        // the pseudo-element combinator and keep looking.
        match iter.next_sequence() {
            Some(Combinator::PseudoElement) => continue,
            _ => break,
        }
    }
    key
}

/// The tag/class/id index over one list of rules — the structure `RuleIndex` has always had,
/// factored out so `PseudoIndex` can have it too. Indices point into the owning `Vec`.
#[derive(Default)]
struct BucketIndex {
    by_id: std::collections::HashMap<String, Vec<u32>>,
    by_class: std::collections::HashMap<String, Vec<u32>>,
    by_tag: std::collections::HashMap<String, Vec<u32>>,
    universal: Vec<u32>,
}

impl BucketIndex {
    fn insert(&mut self, key: Option<(u8, String)>, i: u32) {
        match key {
            Some((0, v)) => self.by_id.entry(v).or_default().push(i),
            Some((1, v)) => self.by_class.entry(v).or_default().push(i),
            Some((2, v)) => self.by_tag.entry(v).or_default().push(i),
            _ => self.universal.push(i),
        }
    }

    /// The universal bucket plus the buckets this element's own tag, id and classes can be in.
    /// Every candidate is still FULLY MATCHED afterwards — this only decides what to skip.
    fn candidates(&self, dom: &Dom, node: NodeId, out: &mut Vec<u32>) {
        out.clear();
        out.extend_from_slice(&self.universal);
        if let Some(tag) = dom.tag_name(node) {
            if let Some(v) = self.by_tag.get(tag) {
                out.extend_from_slice(v);
            }
        }
        if let Some(e) = dom.element(node) {
            let qm = qm_of(dom);
            if let Some(id) = e.attr("id") {
                if let Some(v) = self.by_id.get(&index_key(id, qm)) {
                    out.extend_from_slice(v);
                }
            }
            for c in e.classes() {
                if let Some(v) = self.by_class.get(&index_key(&c, qm)) {
                    out.extend_from_slice(v);
                }
            }
        }
        // Source order, so the `(specificity, order)` sort downstream is stable and correct.
        out.sort_unstable();
    }
}

/// The ids, classes and tags a selector needs on ANCESTORS of its subject: those of every compound joined to the
/// subject by a chain of descendant/child combinators (folded to lowercase, so quirks mode needs no case of its own).
fn anc_required_stylo(
    sel: &selectors::parser::Selector<stylo::selector_parser::SelectorImpl>,
) -> ([u16; 4], u8) {
    use selectors::parser::{Combinator, Component};
    let mut out = [0u16; 4];
    let mut n = 0usize;
    let mut iter = sel.iter();
    // the subject compound
    for _ in &mut iter {}
    loop {
        match iter.next_sequence() {
            // `.a .b::before`: the compound before the pseudo-element link is still the subject
            Some(Combinator::PseudoElement) => for _ in &mut iter {},
            Some(Combinator::Descendant) | Some(Combinator::Child) => {
                for comp in &mut iter {
                    let t = match comp {
                        Component::ID(v) => Some(crate::tok_bit(v.to_string().as_bytes(), true)),
                        Component::Class(v) => Some(crate::tok_bit(v.to_string().as_bytes(), true)),
                        Component::LocalName(l) => {
                            Some(crate::tok_bit(l.lower_name.to_string().as_bytes(), true))
                        }
                        _ => None,
                    };
                    if let (Some(t), true) = (t, n < out.len()) {
                        out[n] = t;
                        n += 1;
                    }
                }
            }
            _ => break,
        }
    }
    (out, n as u8)
}

struct IndexedRule {
    sel: selectors::parser::Selector<stylo::selector_parser::SelectorImpl>,
    /// **The cascade's FIRST sort, and this index did not have it.** 0 = user-agent, 1 = author.
    /// Specificity is only the *third* criterion (origin, then importance, then specificity, then
    /// document order) — so without this a UA `body { margin: 8px }` outranked an author
    /// `* { margin: 0 }`, which is the first rule of every CSS reset on the web. See the sort in
    /// `cascade_element`/`cascade_pseudo` and the note on the UA sheet's `Origin` at its parse site.
    origin_rank: u8,
    /// The rule's cascade LAYER rank — `UNLAYERED` (the maximum) when it is not in a layer at all,
    /// which is the case for the overwhelming majority of rules and is also the WINNING value.
    layer_rank: u16,
    spec: u32,
    order: usize,
    block: ServoArc<stylo::shared_lock::Locked<PropertyDeclarationBlock>>,
    /// The `@container` condition levels this rule is nested under, outermost first — empty for
    /// the vast majority. Unlike `@media` (device-scoped, resolved once at index build), a
    /// container condition is **per-element**: it must be evaluated at match time against the
    /// matching element's nearest ancestor container. Nesting levels AND together; the comma
    /// list inside one level ORs (Stylo's own `container_condition_matches` semantics).
    cq: Vec<ServoArc<Vec<ContainerCondition>>>,
    scope: Option<NodeId>,
}

impl RuleIndex {
    fn build(
        sheets: &[ServoArc<StyloStylesheet>],
        scopes: &[Option<NodeId>],
        guard: &SharedRwLockReadGuard<'_>,
        device: &Device,
        qm: QuirksMode,
    ) -> Self {
        let mut idx = RuleIndex {
            rules: Vec::new(),
            by_id: Default::default(),
            by_class: Default::default(),
            by_tag: Default::default(),
            universal: Vec::new(),
            anc: Default::default(),
            layer_names: Vec::new(),
            cur_layer: UNLAYERED,
            next_layer: 0,
            cur_scope: None,
        };
        let mut order = 0usize;
        let mut cq_stack: Vec<ServoArc<Vec<ContainerCondition>>> = Vec::new();
        for (sheet, &scope) in sheets.iter().zip(scopes) {
            idx.cur_scope = scope;
            let rank = origin_rank(sheet.contents.read_with(guard).origin);
            let rules = sheet.contents.read_with(guard).rules(guard);
            idx.add_rules(
                rules,
                guard,
                device,
                &mut order,
                qm,
                &mut cq_stack,
                rank,
                None,
            );
        }
        idx
    }

    /// The rank of a NAMED layer, allocating it on first sight. Order of first declaration is the
    /// layer's order — whether that first sight is a `@layer a, b;` statement or the block itself.
    fn layer_rank_for(&mut self, name: &str) -> u16 {
        if let Some(i) = self.layer_names.iter().position(|n| n == name) {
            return i as u16;
        }
        let r = self.next_layer;
        self.next_layer = self.next_layer.saturating_add(1);
        self.layer_names.push(name.to_string());
        // `layer_names` is indexed BY RANK, so a name allocated after an anonymous block has to sit
        // at its own rank's index — pad rather than push out of alignment.
        while self.layer_names.len() <= r as usize {
            self.layer_names.push(String::new());
        }
        self.layer_names[r as usize] = name.to_string();
        r
    }

    /// Index one declaration block against one already-`&`-resolved selector list.
    ///
    /// Split out of `add_rules` because **two different `CssRule` variants carry the same payload**:
    /// a `Style` rule (selectors + block) and a `NestedDeclarations` rule (block only, borrowing its
    /// enclosing rule's selectors). Sharing the body is what keeps the two from drifting — the index
    /// KEY derivation, the specificity, the `@container` stack and the document-order counter all
    /// have to be identical or a nested declaration would cascade differently from the sibling
    /// declaration written one line above it.
    fn index_block(
        &mut self,
        selectors: &selectors::SelectorList<stylo::selector_parser::SelectorImpl>,
        block: &ServoArc<stylo::shared_lock::Locked<PropertyDeclarationBlock>>,
        order: &mut usize,
        qm: QuirksMode,
        cq_stack: &[ServoArc<Vec<ContainerCondition>>],
        origin_rank: u8,
    ) {
        for sel in selectors.slice() {
            let key = bucket_key_of(sel, qm);
            let i = self.rules.len() as u32;
            self.rules.push(IndexedRule {
                sel: sel.clone(),
                origin_rank,
                layer_rank: self.cur_layer,
                spec: sel.specificity(),
                order: *order,
                block: block.clone(),
                cq: cq_stack.to_vec(),
                scope: self.cur_scope,
            });
            match key {
                Some((0, v)) => self.by_id.entry(v).or_default().push(i),
                Some((1, v)) => self.by_class.entry(v).or_default().push(i),
                Some((2, v)) => self.by_tag.entry(v).or_default().push(i),
                // `*`, `:hover`, `[attr]` and friends have no cheap key: they must be tried against
                // everything, which is correct and is what `SelectorMap` does too.
                _ => self.universal.push(i),
            }
            *order += 1;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn add_rules(
        &mut self,
        rules: &[CssRule],
        guard: &SharedRwLockReadGuard<'_>,
        device: &Device,
        order: &mut usize,
        qm: QuirksMode,
        cq_stack: &mut Vec<ServoArc<Vec<ContainerCondition>>>,
        origin_rank: u8,
        // The ENCLOSING style rule's selector list, with `&` in it already substituted — `None` at
        // the top level. Threaded so nested `&` can be resolved; see the substitution below.
        parent: Option<&selectors::SelectorList<stylo::selector_parser::SelectorImpl>>,
    ) {
        for rule in rules {
            match rule {
                CssRule::Style(style_rule) => {
                    let sr = style_rule.read_with(guard);
                    // ── **CSS NESTING: `&` MUST BE SUBSTITUTED, OR IT SILENTLY MEANS `<html>`.**
                    //
                    // t659 taught this walk to RECURSE into `sr.rules`, so nested rules are indexed —
                    // but it indexed their selectors VERBATIM, and a verbatim `&` is
                    // `Component::ParentSelector`, which the matcher resolves as:
                    //
                    //     Component::ParentSelector => match context.shared.scope_element {
                    //         Some(ref scope_element) => element.opaque() == *scope_element,
                    //         None => element.is_root(),          // <-- ours: no scope is ever set
                    //     }
                    //
                    // So every `&` in every stylesheet matched **the root element**. Measured against
                    // live Chromium, with `body{margin:0}` so the numbers are comparable:
                    //
                    //   `#a { width:50px; & { width:300px } }`          Chrome 300   ours **50**
                    //   `#h { width:40px; &:not(.x){ width:260px } }`   Chrome 260   ours **40**
                    //   `.p { & > span { width:240px } }`               Chrome 240   ours **73**
                    //   `#other { & .leak { width:500px } }`            Chrome 500   ours **100**
                    //
                    // ⚠ The failure is not a clean "dropped", which is why it survived: a DESCENDANT
                    // form like `& .child` matches *by accident*, because `<html>` really is an
                    // ancestor of everything — so it applies to `.child` **anywhere in the document**,
                    // while carrying the wrong SPECIFICITY (`&` should contribute the parent
                    // selector's, an unresolved one contributes nothing), so it then loses cascade
                    // fights it should win: `#other { & .leak }` reads 100 instead of 500 for exactly
                    // that reason. Over-matching, under-specified, and right often enough to look fine.
                    //
                    // The fix is the one Stylo's own `stylist` uses at rule-collection time
                    // (`replace_parent_selector`): substitute the enclosing rule's selectors into `&`
                    // BEFORE indexing, which corrects matching, specificity and the index KEY together
                    // — a substituted `& .leak` keys on `.leak` with `#other` as a real ancestor
                    // constraint. Implicit nesting (`.child {}` with no `&`) already parses as
                    // `& .child`, so the same call covers it.
                    //
                    // Population is not a guess: the comment on the recursion below records that
                    // **41% of the corpus uses CSS nesting** in its inline `<style>` blocks alone.
                    let resolved: selectors::SelectorList<stylo::selector_parser::SelectorImpl> =
                        match parent {
                            Some(p) => sr.selectors.replace_parent_selector(p),
                            None => sr.selectors.clone(),
                        };
                    self.index_block(&resolved, &sr.block, order, qm, cq_stack, origin_rank);

                    // **CSS NESTING — and this walk was silently dropping all of it.**
                    //
                    // A `StyleRule` carries `rules: Option<Arc<Locked<CssRules>>>` — its *nested* rules.
                    // Stylo parses them correctly and has done all along. This index — added as a cascade
                    // optimisation — read `selectors` and `block` and **never looked at `rules`**, so
                    // every nested rule in every stylesheet was thrown away before it could ever match.
                    //
                    // Measured: **41% of the corpus uses CSS nesting** inside its inline `<style>` blocks
                    // alone (external sheets are not even scanned, so that is a FLOOR). It is the single
                    // largest cause of the "we lose flex/grid on this node" divergence, and of the
                    // "we show what Chrome hides" one — a nested `display: none` never applied either.
                    //
                    // The lesson is the one this project keeps re-learning from the other side: an
                    // optimisation that makes a data structure *smaller* must be asked what it dropped.
                    // This one was measured for speed (cascade 339ms → 199ms) and never once asked
                    // whether the rules it indexed were all the rules there were.
                    if let Some(nested) = &sr.rules {
                        let nested = nested.read_with(guard);
                        // The RESOLVED list, not `sr.selectors`: nesting composes, so `&` inside a
                        // doubly-nested rule must resolve against its parent's already-substituted
                        // selector rather than against another unresolved `&`.
                        self.add_rules(
                            &nested.0,
                            guard,
                            device,
                            order,
                            qm,
                            cq_stack,
                            origin_rank,
                            Some(&resolved),
                        );
                    }
                }
                // ── **A NESTED `@media` LOST ITS DECLARATIONS, AND ONLY ITS DECLARATIONS** (t785).
                //
                // t659 taught this walk to recurse into `sr.rules`, so a nested STYLE rule is
                // indexed. But declarations written *directly* inside a nested group rule are not a
                // style rule at all — CSS Nesting wraps them in an implicit `& { … }`, and Stylo
                // materialises that as its own variant, `CssRule::NestedDeclarations`, carrying a
                // block and NO selectors. It fell into the `_ => {}` arm below and was dropped in
                // silence, which is the shape this project keeps getting caught by: the rule that
                // *has* a selector survives, the one that borrows its parent's does not.
                //
                //     article {
                //       max-width: 423px;                                  <- indexed
                //       @media (min-width: 1018px) { max-width: 974px; }   <- DROPPED, every time
                //     }
                //
                // Measured on `secure5.entertimeonline.com` (a board §8 near-bar site), viewport
                // 1200: Chrome lays the `<article>` out at **487px**, we gave it **1134px** — the
                // page's whole content column, and every descendant with it (the oracle's #1 cause
                // there is `displaced: x ~256px`). A width error is the burndown's ranked #1
                // mechanism precisely because it does not stay a width error: a container a few
                // hundred px too wide re-wraps its prose, and the wrong line count cascades down the
                // rest of the page as `dy`.
                //
                // The enclosing selectors arrive as `parent` — already `&`-substituted by the Style
                // arm above — so this is the same index call with the block that came in here.
                // A `NestedDeclarations` with no parent cannot be produced by the grammar (there is
                // nothing for the implicit `&` to mean at the top level); it is skipped rather than
                // guessed at, because inventing a selector is how a dropped rule becomes a WRONG one.
                CssRule::NestedDeclarations(ndr) => {
                    if let Some(parent) = parent {
                        let ndr = ndr.read_with(guard);
                        self.index_block(parent, &ndr.block, order, qm, cq_stack, origin_rank);
                    }
                }
                CssRule::Media(media_rule) => {
                    let ml = media_rule.media_queries.read_with(guard);
                    let mut custom = CustomMediaEvaluator::none();
                    if ml.evaluate(device, qm, &mut custom) {
                        let nested = media_rule.rules.read_with(guard);
                        self.add_rules(
                            &nested.0,
                            guard,
                            device,
                            order,
                            qm,
                            cq_stack,
                            origin_rank,
                            parent,
                        );
                    }
                }
                CssRule::Supports(supports_rule) => {
                    // **The CASCADE must take the same answer `CSS.supports()` gives**, or a page
                    // gets a different browser depending on which one it asked (the tick-282 bug,
                    // one level down). Stylo's `enabled` says "it parses"; `honest_supports` says
                    // "we render it", and returns `None` — costing nothing — for the conditions
                    // where those are the same question, which is nearly all of them.
                    if supports_rule.enabled
                        && honest_supports(&supports_rule.condition).unwrap_or(true)
                    {
                        let nested = supports_rule.rules.read_with(guard);
                        self.add_rules(
                            &nested.0,
                            guard,
                            device,
                            order,
                            qm,
                            cq_stack,
                            origin_rank,
                            parent,
                        );
                    }
                }
                CssRule::LayerBlock(layer) => {
                    // A named layer keeps ONE rank across every block that reopens it — `@layer a`
                    // written twice is one layer, not two — so the name is looked up rather than
                    // counted. An anonymous block is its own layer by definition and can never be
                    // reopened, so it takes a fresh rank and is not recorded under any name.
                    let outer = self.cur_layer;
                    self.cur_layer = match &layer.name {
                        Some(n) => self.layer_rank_for(&layer_name_string(n)),
                        None => {
                            let r = self.next_layer;
                            self.next_layer = self.next_layer.saturating_add(1);
                            r
                        }
                    };
                    let nested = layer.rules.read_with(guard);
                    self.add_rules(
                        &nested.0,
                        guard,
                        device,
                        order,
                        qm,
                        cq_stack,
                        origin_rank,
                        parent,
                    );
                    self.cur_layer = outer;
                }
                // `@layer reset, theme;` — the STATEMENT form, which declares the order before
                // either block exists. Ignoring it is not a small loss: the statement is the
                // idiomatic way to fix layer order at the top of a sheet precisely so the blocks
                // can then appear in any order, so a walk that ranked layers by first BLOCK would
                // get the common case backwards.
                CssRule::LayerStatement(stmt) => {
                    for name in stmt.names.iter() {
                        self.layer_rank_for(&layer_name_string(name));
                    }
                }
                // `CssRule::Container` never appears here: stylo's servo build parses the
                // `@container` at-rule only under `cfg!(feature = "gecko")` (rule_parser.rs), so
                // the whole block is dropped as an unknown at-rule. The supplement that recovers
                // them is `add_container_supplement` — it lifts the blocks from the sheet SOURCE,
                // parses conditions with Stylo's own public parser, and calls back into
                // `add_rules` with the condition stack.
                _ => {}
            }
        }
    }

    /// Candidate rules for one element: the universal bucket plus the buckets this element's own
    /// tag, id and classes can be in. Every candidate is still fully matched afterwards.
    fn candidates(&self, dom: &Dom, node: NodeId, out: &mut Vec<u32>) {
        out.clear();
        out.extend_from_slice(&self.universal);
        if let Some(tag) = dom.tag_name(node) {
            if let Some(v) = self.by_tag.get(tag) {
                out.extend_from_slice(v);
            }
        }
        if let Some(e) = dom.element(node) {
            // Same key shape as `add_rules` used when bucketing — see `index_key`.
            let qm = qm_of(dom);
            if let Some(id) = e.attr("id") {
                if let Some(v) = self.by_id.get(&index_key(id, qm)) {
                    out.extend_from_slice(v);
                }
            }
            for c in e.classes() {
                if let Some(v) = self.by_class.get(&index_key(&c, qm)) {
                    out.extend_from_slice(v);
                }
            }
        }
        // Source order, so the `(specificity, order)` sort downstream is stable and correct.
        out.sort_unstable();
    }
}

/// A `@container` block lifted from raw sheet source: every enclosing `@container` prelude plus
/// its own (outermost first), the enclosing conditional at-rule preludes to re-wrap the body in
/// (so their gates still apply), and the body source itself.
struct CqBlock {
    cq_preludes: Vec<String>,
    wrappers: Vec<String>,
    body: String,
}

/// Find every `@container` block in `src` — comment- and string-aware, tracking the prelude of
/// each enclosing `{}` so a block nested in `@media`/`@supports`/`@layer` keeps those gates and
/// a block nested in another `@container` stacks both conditions.
///
/// This scanner exists because stylo's servo build parses the `@container` AT-RULE only under
/// `cfg!(feature = "gecko")` (rule_parser.rs) — a compile-time cfg, not a pref, so the whole
/// block is discarded as an unknown at-rule before the cascade ever sees it. The ladder's rung 3
/// (supplement) applies: the conditions and bodies are handed back to Stylo's own PUBLIC parsers
/// (`ContainerCondition::parse`, `Stylesheet::from_str`) — no grammar of our own.
///
/// A `@container` nested inside a STYLE rule (CSS nesting with `&`) is skipped: its inner
/// selectors are relative to the enclosing rule and would match wrongly if re-parsed standalone.
/// Named residue, not silent — the block simply stays off, which is the pre-supplement state.
fn extract_container_blocks(src: &str) -> Vec<CqBlock> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    // (prelude, body_start) for every open `{`.
    let mut stack: Vec<(String, usize)> = Vec::new();
    let mut seg_start = 0usize;
    let mut i = 0usize;
    while i < b.len() {
        match b[i] {
            b'/' if i + 1 < b.len() && b[i + 1] == b'*' => {
                let mut j = i + 2;
                while j + 1 < b.len() && !(b[j] == b'*' && b[j + 1] == b'/') {
                    j += 1;
                }
                i = (j + 2).min(b.len());
            }
            // FL.H3.3.a: an escaped quote OUTSIDE a string is part of an identifier (Tailwind's
            // `.before\:content-\[\"\"\]:before`), not the start of one. Reading it as a string swallowed
            // the rest of a minified sheet, so every `@container` rule after it was never extracted.
            b'\\' => i += 2,
            q @ (b'"' | b'\'') => {
                let mut j = i + 1;
                while j < b.len() && b[j] != q {
                    if b[j] == b'\\' {
                        j += 1;
                    }
                    j += 1;
                }
                i = (j + 1).min(b.len());
            }
            b'{' => {
                let prelude = src[seg_start..i].trim().to_string();
                stack.push((prelude, i + 1));
                seg_start = i + 1;
                i += 1;
            }
            b'}' => {
                if let Some((prelude, body_start)) = stack.pop() {
                    if prelude.starts_with("@container") {
                        let mut cq_preludes = Vec::new();
                        let mut wrappers = Vec::new();
                        let mut ok = true;
                        for (p, _) in &stack {
                            if p.starts_with("@container") {
                                cq_preludes.push(p.clone());
                            } else if p.starts_with("@media")
                                || p.starts_with("@supports")
                                || p.starts_with("@layer")
                            {
                                wrappers.push(p.clone());
                            } else {
                                ok = false; // style-rule nesting — named residue, see above
                                break;
                            }
                        }
                        if ok {
                            cq_preludes.push(prelude);
                            out.push(CqBlock {
                                cq_preludes,
                                wrappers,
                                body: src[body_start..i].to_string(),
                            });
                        }
                    }
                }
                seg_start = i + 1;
                i += 1;
            }
            b';' => {
                seg_start = i + 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    out
}

/// Parse one `@container` prelude's comma list of conditions with Stylo's OWN parser — the exact
/// grammar (`<container-name>? <container-condition>`, cq units, `and`/`or`/`not`) the gecko
/// build runs, reached through its public API.
fn parse_container_conditions(
    prelude: &str,
    url_data: &UrlExtraData,
    qm: QuirksMode,
) -> Option<Vec<ContainerCondition>> {
    let rest = prelude.strip_prefix("@container")?.trim();
    if rest.is_empty() {
        return None;
    }
    let context = stylo::parser::ParserContext::new(
        Origin::Author,
        url_data,
        Some(CssRuleType::Container),
        style_traits::ParsingMode::DEFAULT,
        qm,
        std::borrow::Cow::Owned(Namespaces::default()),
        None,
        None,
        stylo::custom_properties::AttrTaint::default(),
    );
    let mut input = cssparser::ParserInput::new(rest);
    let mut parser = cssparser::Parser::new(&mut input);
    parser
        .parse_comma_separated(|i| ContainerCondition::parse(&context, i))
        .ok()
        .filter(|c| !c.is_empty())
}

impl RuleIndex {
    /// The `@container` supplement: recover the blocks stylo's servo parse discarded (see
    /// [`extract_container_blocks`]) and index their rules with the condition stack attached.
    /// Supplemented rules are ordered after the sheet's own — a same-specificity BASE rule
    /// written after its `@container` override would wrongly lose to it (Chrome keeps source
    /// order). Named residue: overrides overwhelmingly follow their base rule.
    fn add_container_supplement(
        &mut self,
        sheets: &[&Stylesheet],
        lock: &SharedRwLock,
        url_data: &UrlExtraData,
        guard: &SharedRwLockReadGuard<'_>,
        device: &Device,
        qm: QuirksMode,
    ) {
        let mut order = self.rules.len();
        // Document sheets only.
        self.cur_scope = None;
        for sheet in sheets {
            let src = sheet.source();
            if !src.contains("@container") {
                continue;
            }
            for block in extract_container_blocks(src) {
                let mut levels: Vec<ServoArc<Vec<ContainerCondition>>> = Vec::new();
                let mut all_ok = true;
                for p in &block.cq_preludes {
                    match parse_container_conditions(p, url_data, qm) {
                        Some(c) => levels.push(ServoArc::new(c)),
                        None => {
                            all_ok = false;
                            break;
                        }
                    }
                }
                if !all_ok {
                    continue;
                }
                // Re-wrap the body in its enclosing conditional at-rules (outermost first) so
                // their gates re-apply on the standalone parse; a nested `@container` inside
                // this body is dropped by that parse and picked up as its own deeper block.
                let mut text = block.body;
                for w in block.wrappers.iter().rev() {
                    text = format!("{w} {{ {text} }}");
                }
                let parsed = StyloStylesheet::from_str(
                    &text,
                    url_data.clone(),
                    Origin::Author,
                    ServoArc::new(lock.wrap(MediaList::empty())),
                    lock.clone(),
                    None,
                    None,
                    qm,
                    AllowImportRules::No,
                );
                // `IndexedRule` owns its selector clone and refcounts its declaration block, so
                // the temporary stylesheet itself does not need to be kept alive.
                let mut cq_stack = levels;
                let rules = parsed.contents.read_with(guard).rules(guard);
                // Author sheets only (the caller says so, and the UA sheet has no `@container`).
                self.add_rules(
                    rules,
                    guard,
                    device,
                    &mut order,
                    qm,
                    &mut cq_stack,
                    ORIGIN_AUTHOR,
                    None,
                );
            }
        }
    }
}

thread_local! {
    /// `(calls, merge_us, compute_us, to_computed_style_us)` for `cascade_pseudo`'s per-element
    /// tail — the part that runs once per element regardless of how many candidate rules there
    /// were, and therefore the part bucketing cannot touch. Reported by the `CASCADE PHASES` line
    /// under `MANUK_CASCADE_PROFILE=1`.
    static PSEUDO_TAIL: std::cell::Cell<(u64, u128, u128, u128)> =
        const { std::cell::Cell::new((0, 0, 0, 0)) };
}

fn add_pseudo_tail(merge_us: u64, compute_us: u64, to_cs_us: u64) {
    if !profiling() {
        return;
    }
    PSEUDO_TAIL.with(|c| {
        let (n, m, cp, t) = c.get();
        c.set((
            n + 1,
            m + merge_us as u128,
            cp + compute_us as u128,
            t + to_cs_us as u128,
        ));
    });
}

/// Monotonic, like `dom_bindings::REFLOW_COST` and for the same reason: a reset makes a nested
/// caller erase an outer one's accounting, and t1236 shipped that bug once already.
fn pseudo_tail() -> (u64, u128, u128, u128) {
    PSEUDO_TAIL.with(|c| c.get())
}

/// One `::before` / `::after` rule, hoisted out of the sheet tree at index-build time.
struct PseudoRule {
    sel: selectors::parser::Selector<stylo::selector_parser::SelectorImpl>,
    /// Same first-sort as [`IndexedRule::origin_rank`] — the UA sheet's `summary::before` marker
    /// must lose to an author `*::before` the same way its `body` margin loses to an author `*`.
    origin_rank: u8,
    spec: u32,
    /// Global source order across all sheets — counted over *every* selector, matching or not,
    /// so the cascade order is identical to the per-element tree walk this replaces.
    ///
    /// **Belt-and-braces, and measured to be so.** G_PSEUDO_CASCADE's RED patches show that
    /// neither zeroing this field nor skipping the increment on non-pseudo selectors changes any
    /// result: rules are collected in source order and the winner sort is stable, so source order
    /// already survives. It is kept because it makes the ordering explicit rather than a property
    /// of two other things staying true — but it should not be mistaken for what is load-bearing.
    order: usize,
    block: ServoArc<stylo::shared_lock::Locked<PropertyDeclarationBlock>>,
    scope: Option<NodeId>,
}

/// **The `::before`/`::after` rules, collected ONCE per document instead of per element.**
///
/// `RuleIndex`'s doc comment above records that `cascade_one_element` used to walk every rule in
/// every sheet for every element, that this made the cascade O(elements × rules), and that
/// bucketing fixed it. **The pseudo-element path never got that fix**, and it is worse than the
/// original: `cascade_pseudo` ran the whole recursive descent over all 69 sheets *twice per
/// element* — re-reading every `Locked` rule list under the guard, re-evaluating every `@media`
/// query against the same unchanged device, and re-testing every selector's `pseudo_element()` —
/// to find the handful of rules that carry a pseudo at all.
///
/// Measured on a wix.com snapshot (10,424 nodes, 1.8 MB of CSS in 68 blocks) with
/// `MANUK_CASCADE_PROFILE=1`: **9.0 s of each 19.5 s cascade — 46% — was this function**, and the
/// cascade runs 8× per page load, so it was ~72 s of a 165 s load.
///
/// The hoist changes no semantics. The same selectors are tested with the same
/// `ForStatelessPseudoElement` matching mode, the same specificity, and the same global source
/// order — the `order` counter is advanced over every selector during collection exactly as the
/// walk advanced it. What disappears is only work whose result could not vary by element: the tree
/// descent, the lock reads, and the media-query evaluation, all of which depend on the device and
/// the sheets, not on the element being styled.
struct PseudoIndex {
    before: Vec<PseudoRule>,
    after: Vec<PseudoRule>,
    /// ⚠⚠⚠ **The tag/class/id buckets, one per pseudo, added t1239.** `PseudoIndex` hoisted the
    /// *collection* of these rules out of the per-element loop and left the *matching* as a linear
    /// scan of every collected rule for every element — the exact O(elements × rules) shape that
    /// `RuleIndex`'s bucketing had already been built to fix, one struct away in the same file.
    /// Measured on `bhramarah.in` (23,001 elements, 51 sheets): pseudo matching was **43% of an
    /// 8,208 ms cascade — 3,531 ms, twice what matching every ordinary selector cost**.
    ///
    /// The buckets are parallel to the three `Vec`s above and index into them.
    idx_before: BucketIndex,
    idx_after: BucketIndex,
    idx_first_letter: BucketIndex,
    /// `::first-letter` — a THIRD bucket, and it is here rather than in its own index because the
    /// collection walk is the expensive half and it is already paying for it. Stylo's *servo*
    /// build has `PseudoElement::FirstLetter` and the selectors crate accepts the CSS2 single-colon
    /// spelling (`p:first-letter`), so both spellings arrive here already parsed — the reason this
    /// pseudo did nothing for 1077 ticks was that nobody ever asked `sel.pseudo_element()` about it.
    first_letter: Vec<PseudoRule>,
    cur_scope: Option<NodeId>,
}

impl PseudoIndex {
    fn build(
        sheets: &[ServoArc<StyloStylesheet>],
        scopes: &[Option<NodeId>],
        guard: &SharedRwLockReadGuard<'_>,
        device: &Device,
        qm: QuirksMode,
    ) -> Self {
        let mut idx = PseudoIndex {
            cur_scope: None,
            before: Vec::new(),
            after: Vec::new(),
            first_letter: Vec::new(),
            idx_before: BucketIndex::default(),
            idx_after: BucketIndex::default(),
            idx_first_letter: BucketIndex::default(),
        };
        let mut order = 0usize;
        for (sheet, &scope) in sheets.iter().zip(scopes) {
            idx.cur_scope = scope;
            let rank = origin_rank(sheet.contents.read_with(guard).origin);
            let rules = sheet.contents.read_with(guard).rules(guard);
            idx.collect(&rules, guard, device, qm, &mut order, rank);
        }
        idx
    }

    fn collect(
        &mut self,
        rules: &[CssRule],
        guard: &SharedRwLockReadGuard<'_>,
        device: &Device,
        qm: QuirksMode,
        order: &mut usize,
        origin_rank: u8,
    ) {
        use stylo::selector_parser::PseudoElement as Pe;
        for rule in rules {
            match rule {
                CssRule::Style(style_rule) => {
                    let sr = style_rule.read_with(guard);
                    for sel in sr.selectors.slice() {
                        // Advance the counter for EVERY selector, matching or not — the source
                        // order this produces has to be the same one the per-element walk
                        // produced, or rules that tie on specificity would reorder.
                        let bucket = match sel.pseudo_element() {
                            Some(&Pe::Before) => Some((&mut self.before, &mut self.idx_before)),
                            Some(&Pe::After) => Some((&mut self.after, &mut self.idx_after)),
                            Some(&Pe::FirstLetter) => {
                                Some((&mut self.first_letter, &mut self.idx_first_letter))
                            }
                            _ => None,
                        };
                        if let Some((bucket, index)) = bucket {
                            // ⚠ The key comes from the SAME helper `RuleIndex` uses. A `::before`
                            // selector's rightmost compound carries the pseudo AND its subject's
                            // tag/class/id (`.icon::before` → class `icon`), so the ordinary key is
                            // the right one — a pseudo needs no special case, which is part of why
                            // this was easy to leave undone.
                            index.insert(bucket_key_of(sel, qm), bucket.len() as u32);
                            bucket.push(PseudoRule {
                                sel: sel.clone(),
                                origin_rank,
                                spec: sel.specificity(),
                                order: *order,
                                block: sr.block.clone(),
                                scope: self.cur_scope,
                            });
                        }
                        *order += 1;
                    }
                }
                // `@media` is device-scoped, so it is evaluated ONCE here rather than once per
                // element. That is the single largest saving in this type: the old path called
                // `ml.evaluate` for every media block for every element.
                CssRule::Media(media_rule) => {
                    let ml = media_rule.media_queries.read_with(guard);
                    let mut custom = CustomMediaEvaluator::none();
                    if ml.evaluate(device, qm, &mut custom) {
                        let nested = media_rule.rules.read_with(guard);
                        self.collect(&nested.0, guard, device, qm, order, origin_rank);
                    }
                }
                CssRule::Supports(supports_rule) => {
                    // Same honest verdict as `RuleIndex::add_rules` — a `::before` rule inside an
                    // `@supports` the page should not have entered must not apply either.
                    if supports_rule.enabled
                        && honest_supports(&supports_rule.condition).unwrap_or(true)
                    {
                        let nested = supports_rule.rules.read_with(guard);
                        self.collect(&nested.0, guard, device, qm, order, origin_rank);
                    }
                }
                CssRule::LayerBlock(layer_rule) => {
                    let nested = layer_rule.rules.read_with(guard);
                    self.collect(&nested.0, guard, device, qm, order, origin_rank);
                }
                _ => {}
            }
        }
    }

    fn rules_for(&self, want: &stylo::selector_parser::PseudoElement) -> &[PseudoRule] {
        use stylo::selector_parser::PseudoElement as Pe;
        match want {
            Pe::Before => &self.before,
            Pe::After => &self.after,
            Pe::FirstLetter => &self.first_letter,
            // Only the three pseudos above are resolved here; anything else has no rules to offer.
            _ => &[],
        }
    }

    /// The bucket index parallel to [`rules_for`]'s `Vec`.
    fn index_for(&self, want: &stylo::selector_parser::PseudoElement) -> Option<&BucketIndex> {
        use stylo::selector_parser::PseudoElement as Pe;
        match want {
            Pe::Before => Some(&self.idx_before),
            Pe::After => Some(&self.idx_after),
            Pe::FirstLetter => Some(&self.idx_first_letter),
            _ => None,
        }
    }

    /// Whether any rule in the document targets a generated-content pseudo at all.
    ///
    /// The overwhelmingly common case on real pages is a handful; a fair number of documents have
    /// none, and those should not pay a per-element call at all.
    fn is_empty(&self) -> bool {
        self.before.is_empty() && self.after.is_empty() && self.first_letter.is_empty()
    }
}

fn match_rules_recursive(
    rules: &[CssRule],
    guard: &SharedRwLockReadGuard<'_>,
    device: &Device,
    el: &StyloElement<'_>,
    caches: &mut SelectorCaches,
    winners: &mut Vec<(
        u32,
        usize,
        ServoArc<stylo::shared_lock::Locked<PropertyDeclarationBlock>>,
    )>,
    order: &mut usize,
) {
    for rule in rules {
        match rule {
            CssRule::Style(style_rule) => {
                let sr = style_rule.read_with(guard);
                for sel in sr.selectors.slice() {
                    let mut ctx = MatchingContext::new(
                        MatchingMode::Normal,
                        None,
                        caches,
                        qm_of(el.dom),
                        NeedsSelectorFlags::No,
                        MatchingForInvalidation::No,
                    );
                    if matches_selector(sel, 0, None, el, &mut ctx) {
                        winners.push((sel.specificity(), *order, sr.block.clone()));
                    }
                    *order += 1;
                }
            }
            CssRule::Media(media_rule) => {
                let ml = media_rule.media_queries.read_with(guard);
                let mut custom = CustomMediaEvaluator::none();
                if ml.evaluate(device, qm_of(el.dom), &mut custom) {
                    let nested = media_rule.rules.read_with(guard);
                    match_rules_recursive(&nested.0, guard, device, el, caches, winners, order);
                }
            }
            // `@supports` — feature queries. Skipping these was NOT a harmless simplification: the
            // modern web uses `@supports` for progressive enhancement, hiding a legacy fallback and
            // revealing the real layout inside the block. Ignoring it means we silently rendered
            // the FALLBACK of every such site. (Wikipedia hides its whole TOC sidebar with
            // `display:none`, then re-shows it inside `@supports (display:grid)` — so the sidebar
            // simply never appeared.) Stylo evaluates the condition at parse time into `enabled`.
            CssRule::Supports(supports_rule) => {
                // Same honest verdict as `RuleIndex::add_rules` — this is the per-element matcher
                // the index replaced, and the two must not disagree about which branch a page took.
                if supports_rule.enabled
                    && honest_supports(&supports_rule.condition).unwrap_or(true)
                {
                    let nested = supports_rule.rules.read_with(guard);
                    match_rules_recursive(&nested.0, guard, device, el, caches, winners, order);
                }
            }
            // `@layer` — a cascade layer's rules still apply (layer *ordering* is not modelled, so
            // they cascade by specificity/order like any author rule). Dropping them entirely would
            // lose real styles; modern design systems ship whole sheets inside `@layer`.
            CssRule::LayerBlock(layer_rule) => {
                let nested = layer_rule.rules.read_with(guard);
                match_rules_recursive(&nested.0, guard, device, el, caches, winners, order);
            }
            _ => {}
        }
    }
}

/// Compute one element's `ComputedValues`: match author rules, merge, cascade.
#[allow(clippy::too_many_arguments)]
/// Cascade a `::before` / `::after` **pseudo-element** and return its style, if any rule gives it
/// `content`.
///
/// Generated content is not a DOM node — script must never see it — so it is computed here and
/// carried on the originating element's style, then materialised as inline items at layout time.
/// Without it the web loses its icons, its quotation marks, its counters, its dividers and a great
/// deal of its layout scaffolding, all silently.
#[allow(clippy::too_many_arguments)]
fn cascade_pseudo(
    stylist: &Stylist,
    pseudo_index: &PseudoIndex,
    caches: &mut SelectorCaches,
    lock: &SharedRwLock,
    guard: &SharedRwLockReadGuard<'_>,
    guards: &StylesheetGuards<'_>,
    el: &StyloElement<'_>,
    url_data: &UrlExtraData,
    parent_cv: &ServoArc<ComputedValues>,
    want: stylo::selector_parser::PseudoElement,
) -> Option<crate::ComputedStyle> {
    let all = pseudo_index.rules_for(&want);
    if all.is_empty() {
        return None;
    }
    // **Only the rules whose rightmost compound could match this element**, the same narrowing
    // `RuleIndex` has always done for ordinary selectors — every survivor is still fully matched
    // below, so this decides what to SKIP and never what applies. Before t1239 this was `all`, and
    // it was 43% of the cascade on a 23,001-element page.
    let Some(index) = pseudo_index.index_for(&want) else {
        return None;
    };
    let mut picked: Vec<u32> = Vec::new();
    index.candidates(el.dom, el.node, &mut picked);
    if picked.is_empty() {
        return None;
    }
    let mut winners: Vec<(
        u8,
        u16,
        u32,
        usize,
        ServoArc<stylo::shared_lock::Locked<PropertyDeclarationBlock>>,
    )> = Vec::new();
    let at = TreeScope::of(el.dom, el.node);
    for i in picked {
        let r = &all[i as usize];
        let Some(reach) = reach_of(el.dom, &at, r.scope, r.origin_rank, &r.sel) else {
            continue;
        };
        let mut ctx = MatchingContext::new(
            MatchingMode::ForStatelessPseudoElement,
            None,
            caches,
            qm_of(el.dom),
            NeedsSelectorFlags::No,
            MatchingForInvalidation::No,
        );
        if matches_reached(&r.sel, el, &mut ctx, reach) {
            // ⚠ The PSEUDO index does not carry a layer rank yet — `UNLAYERED` for every rule, so
            // this sort behaves exactly as it did before layers were ranked. Stated rather than
            // silently omitted: `@layer { .x::before { … } }` still loses to nothing, which is the
            // pre-t790 behaviour and a named residue, not a claim.
            let rank = if reach.from_inner_tree() {
                ORIGIN_INNER_TREE
            } else {
                r.origin_rank
            };
            winners.push((rank, UNLAYERED, r.spec, r.order, r.block.clone()));
        }
    }
    if winners.is_empty() {
        return None;
    }
    // ORIGIN FIRST, then LAYER, then specificity, then document order (CSS Cascade §6). Sorting on
    // `(spec, order)` alone let the UA sheet's type selectors beat an author reset's `*`; sorting
    // without the layer term let a layer beat the unlayered rules it exists to lose to.
    winners.sort_by_key(|(rank, layer, spec, ord, _)| (*rank, *layer, *spec, *ord));
    let container_vars =
        container_vars_block(el.store, el.node, parent_cv, url_data, qm_of(el.dom));
    let mut ascending: Vec<(&PropertyDeclaration, Importance)> = Vec::new();
    if let Some(block) = &container_vars {
        ascending.extend(block.declaration_importance_iter());
    }
    for (_, _, _, _, block) in &winners {
        for (decl, importance) in block.read_with(guard).declaration_importance_iter() {
            ascending.push((decl, importance));
        }
    }
    // ⚠⚠⚠ **THE PER-ELEMENT TAIL, and t1239 says this is where the 43% has to be.** Bucketing cut
    // the candidate set 28 → 2 and `pseudo_ms` did not move, which rules out selector matching:
    // whatever this function costs, it is paid once per element that has ANY matching pseudo rule,
    // and a `*::before` in the universal bucket makes that EVERY element on the page. Split three
    // ways because they are three different fixes — a merge, an allocation, and Stylo's whole
    // computed-value pipeline.
    let t_merge = WallTimer::start();
    let arc = ServoArc::new(lock.wrap(merge_ascending(&ascending)));
    let us_merge = t_merge.elapsed_us();
    let t_compute = WallTimer::start();
    let cv = stylist.compute_for_declarations::<StyloElement>(guards, parent_cv, arc);
    let us_compute = t_compute.elapsed_us();
    use stylo::values::generics::counters::{Content, ContentItem};
    // ⚠⚠⚠ **THE `content` TEST MOVED ABOVE `to_computed_style`, AND THAT REORDER IS THE FIX.**
    // Only a pseudo whose `content` produced something generates a box at all — and the test reads
    // straight off Stylo's `cv`, so it never needed our conversion to answer. Below it, this
    // function converted ~200 fields into a `ComputedStyle` and then threw the result away for
    // every element whose `::before` resolved to `normal` — which, with a `*::before` anywhere in
    // the page's CSS, is nearly every element on it.
    //
    // Measured t1240 on `bhramarah.in` (23,001 elements): `to_computed_style` was **2,886 ms of the
    // 3,542 ms pseudo phase (81%)** across 18,364 calls, and the same function is another 1,483 ms
    // on the ordinary-element path — **53% of the entire 8,196 ms cascade in one conversion.**
    //
    // ⚠ `::first-letter` must NOT take this gate: it re-styles text the author already wrote, so
    // requiring `content` would drop every real rule on the web (`p:first-letter { font-size:200% }`
    // sets no `content` and never will). Its early return is BELOW, after the conversion it needs.
    let raw_content = cv.get_counters().clone_content();
    let is_first_letter = want == stylo::selector_parser::PseudoElement::FirstLetter;
    if !is_first_letter && matches!(raw_content, Content::Normal | Content::None) {
        return None;
    }
    let t_to_cs = WallTimer::start();
    let mut cs = to_computed_style(&cv);
    let us_to_cs = t_to_cs.elapsed_us();
    add_pseudo_tail(us_merge, us_compute, us_to_cs);
    if is_first_letter {
        return Some(cs);
    }
    let parts = match raw_content {
        Content::Items(items) => {
            let mut out: Vec<crate::ContentPart> = Vec::new();
            // Adjacent literal text coalesces, so `"S" counter(x) ". "` is three parts and not five
            // — the counter is the ONLY thing that has to stay separate.
            let mut push_text = |out: &mut Vec<crate::ContentPart>, t: &str| {
                if t.is_empty() {
                    return;
                }
                match out.last_mut() {
                    Some(crate::ContentPart::Text(prev)) => prev.push_str(t),
                    _ => out.push(crate::ContentPart::Text(t.to_string())),
                }
            };
            // ⭐⭐⭐ **`alt_start` SPLITS ONE DECLARATION INTO WHAT IS DRAWN AND WHAT IS
            // ANNOUNCED, AND THIS LOOP USED TO WALK STRAIGHT PAST IT.** Stylo hands over
            // `ContentItems { items, alt_start }` — a flat list plus the index where the text after
            // the `/` begins (`alt_start == items.len()` means there was no `/`). Iterating the
            // whole list PAINTS the accessible text onto the page, which is the exact opposite of
            // what the author asked for: `::before { content: "★" / "" }` means *draw a star,
            // announce nothing*, and `content: "" / counter(step)` means *announce a step number
            // that is not drawn*.
            //
            // Chrome-measured, `16px/24px monospace` in a 400px block:
            //
            // ```text
            //   content: " before " / " alt-before "  (+ ::after)   173.4 wide    ours 192.7
            //   content: " before " / " start " attr(data-alt) " end "  115.6     ours 125.2
            //   content: "before" / ""                              106.0         ours  48.2
            // ```
            //
            // The last row is the one that shows it is not merely "a bit of extra text": an empty
            // alt made the whole pseudo vanish.
            let alt_start = items.alt_start.min(items.items.len());
            for it in items.items[..alt_start].iter() {
                match it {
                    ContentItem::String(sv) => push_text(&mut out, sv),
                    // `content: attr(name)` — the element's attribute value, or the EMPTY string
                    // when the attribute is absent (CSS2.1). Pushing nothing on a miss is exactly
                    // that: `a::after{content:" ("attr(href)")"}` still renders the parentheses,
                    // and `[data-x]::before{content:attr(data-x)}` draws the datum. Namespace is
                    // ignored — attributes are keyed by qualified (already-lowercased for HTML)
                    // name here, and a namespaced `attr()` in `content` is vanishingly rare.
                    ContentItem::Attr(a) => {
                        if let Some(v) = el.attr(&a.attribute) {
                            push_text(&mut out, v);
                        }
                    }
                    // ⚠⚠⚠ **THIS ARM USED TO BE THE `_ => {}` THAT ATE EVERY CSS COUNTER (t1095).**
                    // Stylo parses `counter(sec)` perfectly well; we dropped it, and because the
                    // string terms around it survived, the symptom was a pseudo exactly one
                    // counter-width too narrow — `"S. "` where Chrome draws `"S1. "`. The value
                    // cannot be resolved HERE: it is a function of document order, which the
                    // cascade does not know. So the term travels unresolved and layout's walk
                    // fills it in.
                    ContentItem::Counter(name, _style) => {
                        out.push(crate::ContentPart::Counter(name.0.to_string()))
                    }
                    _ => {}
                }
            }
            // The ALT half, built by the same arms so the two cannot diverge in what they support.
            // `None` means the declaration had no `/`; an EMPTY vec means the author wrote `/ ""`
            // and must NOT fall back to the rendered text.
            //
            // ⚠ `alt_start == items.len()` is stylo's encoding of *"there was no `/`"*, so `None`
            // and `Some(vec![])` are genuinely different answers here and the caller depends on it:
            // `None` falls back to the rendered text for the name, `Some(vec![])` announces nothing.
            let alt = (alt_start < items.items.len()).then(|| {
                let mut a: Vec<crate::ContentPart> = Vec::new();
                let mut push_alt = |out: &mut Vec<crate::ContentPart>, t: &str| {
                    if t.is_empty() {
                        return;
                    }
                    match out.last_mut() {
                        Some(crate::ContentPart::Text(prev)) => prev.push_str(t),
                        _ => out.push(crate::ContentPart::Text(t.to_string())),
                    }
                };
                for it in items.items[alt_start..].iter() {
                    match it {
                        ContentItem::String(sv) => push_alt(&mut a, sv),
                        ContentItem::Attr(at) => {
                            if let Some(v) = el.attr(&at.attribute) {
                                push_alt(&mut a, v);
                            }
                        }
                        ContentItem::Counter(name, _style) => {
                            a.push(crate::ContentPart::Counter(name.0.to_string()))
                        }
                        _ => {}
                    }
                }
                a
            });
            (out, alt)
        }
        _ => return None,
    };
    let (parts, alt) = parts;
    cs.counter_reset = counter_pairs(&cv.get_counters().clone_counter_reset());
    cs.counter_increment = counter_pairs(&cv.get_counters().clone_counter_increment());
    // `counter-set` — the third action, and NOT a synonym for either other one: `reset` creates a
    // counter, `set` assigns to one that already exists. Both cascades were missing it.

    cs.content = Some(parts);
    cs.content_alt = alt;
    Some(cs)
}

/// Stylo's `counter-reset` / `counter-increment` lists → `(name, value)` pairs.
///
/// Both properties `Deref` to `[CounterPair<i32>]`, and the two differ ONLY in their implied
/// integer (0 vs 1) — which Stylo has already applied during parsing, so one mapper serves both.
/// `reversed(name)` is dropped: it is a CSS Lists Level 3 addition with no consumer here yet, and a
/// silently wrong direction would be worse than the absent feature.
fn counter_pairs(
    list: &[stylo::values::generics::counters::CounterPair<i32>],
) -> Vec<(String, i32)> {
    list.iter()
        .filter(|p| !p.is_reversed)
        .map(|p| (p.name.0.to_string(), p.value))
        .collect()
}

/// An SVG `<length>` attribute value whose unit the HTML dimension-attribute grammar does not
/// know (`em`, `ex`, `rem`, `pt`, `pc`, `mm`, `cm`, `in`), as a CSS length for the hint block. Plain
/// numbers, `px` and `%` return `None`: `parse_dimension_attr_dim` already owns those.
fn svg_length_css(v: &str) -> Option<String> {
    let v = v.trim();
    let split = v
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .filter(|&i| i > 0)?;
    let (num, unit) = v.split_at(split);
    let n: f32 = num.parse().ok()?;
    if !n.is_finite() {
        return None;
    }
    let unit = unit.to_ascii_lowercase();
    matches!(
        unit.as_str(),
        "em" | "ex" | "rem" | "pt" | "pc" | "mm" | "cm" | "in"
    )
    .then(|| format!("{n}{unit}"))
}

/// Build the single `PropertyDeclarationBlock` that `Stylist::compute_for_declarations` will
/// cascade, from every winning declaration in **ascending** cascade priority.
///
/// ⚠⚠⚠ **`compute_for_declarations` is FIRST-SEEN-WINS, and it resolves logical properties to
/// physical ones as it goes.** Both halves of that sentence are load-bearing and neither is in its
/// signature:
///
/// - It calls `properties::apply_declarations` with `block.declaration_importance_iter()` —
///   **forward**, not the `next_back()` walk the rule-tree path uses (`stylist.rs`
///   `compute_for_declarations`; `properties/cascade.rs` `DeclarationIterator::next`).
/// - `Cascade::apply_one_longhand` returns early on `self.seen.contains(longhand_id)`, and `seen` is
///   keyed on the id **after** `to_physical(writing_mode)` (`properties/cascade.rs`
///   `apply_non_prioritary_properties`).
///
/// So the block must be handed over **highest priority first**. Pushing in ascending order — which
/// is what this function replaced — was right for every property whose two declarations share a
/// `LonghandId`, purely because `PropertyDeclarationBlock::push` de-duplicates on `id()` and appends
/// the newcomer at the end, collapsing them to one. It was **inverted** for the one case `push`
/// cannot collapse: a **logical** and a **physical** declaration of the same side. `margin-left` and
/// `margin-inline-start` are different `LonghandId`s, so both survived into the block, and
/// first-seen-wins then handed the win to the **lower**-priority one. Measured, 7 conflicts of 7:
///
/// ```text
///     #r1 { margin-inline: 20px }  #r1 { margin: 0 }        Chrome ml=0    ours ml=20
///     #r2 { margin: 0 }  #r2 { margin-inline: 20px }        Chrome ml=20   ours ml=0
///     #r5.t { margin-left: 5px }  #r5 { margin-inline-start: 20px }
///                                                           Chrome ml=5    ours ml=20
/// ```
///
/// `* { margin: 0 }` and `* { padding: 0 }` open every CSS reset on the web, and any rule spelled
/// logically was immune to them — the reset lost to the thing it exists to remove.
///
/// Two declarations of the same physical side cannot both be in the block after this, so `push`'s
/// own de-duplication never fires and the block's order is exactly the order chosen here.
///
/// **`!important` first, then normal**, each descending — because every declaration handed to
/// `compute_for_declarations` carries the *same* `CascadePriority`, so Stylo cannot rank importance
/// for us. That reproduces the previous behaviour exactly (`push` refused to let a normal
/// declaration displace an important one). ⚠ It also preserves the pre-existing residue that
/// UA-`!important` does **not** outrank author-`!important`: our `origin_rank` orders normal
/// declarations correctly, and inverting it for the important pass is a separate, named fix.
/// ⚠ **The input BORROWS its declarations, and that is a perf property, not a style choice.** The
/// first draft collected `Vec<(PropertyDeclaration, Importance)>` and then cloned again into the
/// block — **two clones per declaration on the cascade's hot path**, where the old code did one, for
/// every element on every page. Borrowing makes it **one clone per SURVIVING declaration**, so a
/// losing declaration is never cloned at all: strictly fewer clones than the ascending push it
/// replaced, which also paid `push`'s linear scan-and-remove on every override.
/// **HTML's dimension attributes, as a real declaration block at a real origin.**
///
/// `<img width="100" height="40">` maps to `width: 100px; height: 40px` in the *presentational
/// hints* origin, which every author declaration outranks. Building it here — rather than poking
/// the computed style afterwards — is what makes `style="height:auto"` win, because the cascade can
/// see two declarations where a post-cascade pass sees one computed value.
///
/// ⚠ **Only the seven replaced elements whose attributes HTML defines as mapping to CSS.** A
/// `<table width>` or `<td width>` is a different (also-real) mapping with its own quirks and is
/// deliberately out of scope here rather than swept in on a guess — the tags listed are exactly the
/// ones the pass this replaces already covered, so the change is an origin change and not a scope
/// change. That matters: it means a regression here can only come from the ORIGIN being wrong,
/// which is the one thing the gate checks.
///
/// The value is re-serialised through `parse_dimension_attr_dim` rather than passed through raw, so
/// HTML's own attribute grammar (`"100"`, `"100px"`, `"50%"`, and the junk it tolerates) is parsed
/// exactly once, in the one function that already knew how.
fn presentational_hint_block(
    el: &StyloElement<'_>,
    node: NodeId,
    url_data: &UrlExtraData,
) -> Option<PropertyDeclarationBlock> {
    let tag = el.dom.tag_name(node)?;
    let e0 = el.dom.element(node)?;
    let mut css = String::new();
    // ── **HTML's `align` ATTRIBUTE → `text-align`, AND IT IS THREE DIFFERENT MAPPINGS.**
    //
    // Measured in headless Chrome (`getComputedStyle().textAlign`), not reasoned from the prose:
    //
    // ```text
    //   <div align=center>   -webkit-center     <h1 align=center>      center
    //   <div align=left>     -webkit-left       <section align=center> center
    //   <div align=right>    -webkit-right      <li align=right>       right
    //   <div align=justify>  justify            <fieldset align=right> right
    //   <div align=middle>   -webkit-center     <legend align=right>   right
    //   <p align=center>     -webkit-center     <blockquote align=right> right
    //   <tbody align=right>  -webkit-right      <img align=right>      start   (float:right)
    //   <tr align=center>    -webkit-center     <table align=right>    start   (float:right)
    //   <td align=center>    -webkit-center     <iframe align=right>   start   (float:right)
    //   <col align=right>    -webkit-right      <hr align=right>       start
    //   <caption align=right> -webkit-center*   <input align=right>    start
    //   <td align=justify>   justify            <marquee align=right>  start
    // ```
    //
    // (*the caption row read `-webkit-center` because its `<table>` ancestor is not what it
    // inherits from — it maps like the other table parts.)
    //
    // So there are exactly three families and the middle one is the whole point of this tick:
    //
    // 1. **The replaced/floating set** — `img`, `object`, `embed`, `iframe`, `table`, plus `hr`,
    //    `input`, `marquee` — where `align` means FLOAT or vertical alignment and must NOT become a
    //    `text-align`. Excluded here; the float half is a separate, named mapping (see NEXT).
    // 2. **`div`, `p` and the table parts** (`caption`, `thead`, `tbody`, `tfoot`, `tr`, `td`,
    //    `th`, `col`, `colgroup`) — the LEGACY keywords, which a `<table>` then resets and which
    //    align block children. Blink spells this in `HTMLDivElement`/`HTMLParagraphElement`/
    //    `HTMLTablePartElement::CollectStyleForPresentationAttribute`.
    // 3. **Everything else** — the literal value, with `middle` folded to `center`
    //    (`HTMLElement::CollectStyleForPresentationAttribute`). An unknown value (`char`, `absbottom`)
    //    parses to nothing and the element simply inherits, which is what Chrome does with it.
    //
    // At hint ORIGIN, like every other mapping here, so an author's `text-align` still wins — the
    // t1364/t1365 lesson about `cellspacing` and `cellpadding`, which were assigned onto the
    // computed style and beat the author's own stylesheet.
    if let Some(a) = e0.attr("align") {
        const NO_TEXT_ALIGN: &[&str] = &[
            "img", "object", "embed", "iframe", "applet", "table", "hr", "input", "marquee",
        ];
        const LEGACY: &[&str] = &[
            "div", "p", "caption", "thead", "tbody", "tfoot", "tr", "td", "th", "col", "colgroup",
        ];
        let a = a.trim();
        if !NO_TEXT_ALIGN.contains(&tag) {
            let v = if LEGACY.contains(&tag) {
                match a.to_ascii_lowercase().as_str() {
                    "center" | "middle" => Some("-moz-center"),
                    "left" => Some("-moz-left"),
                    "right" => Some("-moz-right"),
                    "justify" => Some("justify"),
                    _ => None,
                }
            } else {
                match a.to_ascii_lowercase().as_str() {
                    "middle" | "center" => Some("center"),
                    "left" => Some("left"),
                    "right" => Some("right"),
                    "justify" => Some("justify"),
                    _ => None,
                }
            };
            if let Some(v) = v {
                css.push_str(&format!("text-align:{v};"));
            }
        }
        // ── ⭐ **THE OTHER HALF OF `align` IS `float`, AND THE TAG IS NOT WHAT DECIDES IT.**
        //
        // Family 1 above is the set that must not become a `text-align`. It is NOT the set that
        // floats, and reading it as one is the mistake this block exists to avoid — measured in
        // headless Chrome (`getComputedStyle().float`), one element per row:
        //
        // ```text
        //   img     align=left|right   float:left|right + vertical-align:top
        //   object  align=left|right   float:left|right + vertical-align:top
        //   embed   align=left|right   float:left|right + vertical-align:top
        //   iframe  align=left|right   float:left|right + vertical-align:top
        //   table   align=left|right   float:left|right   ONLY — no vertical-align
        //   input   align=left|right   float:NONE          ← type=text
        //   input   align=left|right   float:left|right + vertical-align:top   ← type=IMAGE
        //   hr      align=left|right   float:NONE   applet  float:NONE
        //   marquee align=left|right   float:NONE   video/canvas/svg/button/select/textarea NONE
        // ```
        //
        // ⭐⭐ **`<input>` IS THE ROW THAT PROVES THE KEY IS NOT THE TAG.** The same element name
        // floats or does not float depending on its `type`, because Blink reaches this mapping from
        // `HTMLImageElement`/`HTMLObjectElement`/`HTMLEmbedElement`/`HTMLIFrameElement` and from
        // `HTMLInputElement` **only in the image type's branch**. Every tag-keyed implementation —
        // including the obvious one, "float everything in `NO_TEXT_ALIGN`" — passes every other row
        // in this table and fails that one, and also invents floats on `hr`, `applet` and `marquee`,
        // which the prose lists (ours included, until now) all claim are in the set.
        //
        // ⚠ **`vertical-align` IS NOT WRITTEN HERE, AND THAT IS NOT AN OVERSIGHT.** It is one of the
        // properties this file RECOVERS from `MinimalCascade` wholesale after Stylo has run (stylo
        // 0.19 exposes no computed longhand for it — see the recovery block above), so a declaration
        // put in this hint block would be overwritten and inert. It is the same trap t923 hit with
        // `sup` and t1366 hit with `<td>`. The alignment half lives in `apply_ua_defaults`, which is
        // MinimalCascade's own hint site and runs *before* author rules, so it keeps the origin
        // ordering a presentational hint is supposed to have.
        let alignment_attr_element = matches!(tag, "img" | "object" | "embed" | "iframe")
            || (tag == "input"
                && e0
                    .attr("type")
                    .is_some_and(|t| t.trim().eq_ignore_ascii_case("image")));
        if alignment_attr_element || tag == "table" {
            match a.to_ascii_lowercase().as_str() {
                "left" => css.push_str("float:left;"),
                "right" => css.push_str("float:right;"),
                // `align=center` on a `<table>` is `margin-inline: auto`, not a float, and it is
                // applied further up; everything else in the attribute's vocabulary is the
                // vertical-alignment half and has no `float` at all.
                _ => {}
            }
        }
    }
    // The replaced set, plus the table/legacy set that `apply_presentational_hints` used to size
    // in a second post-cascade pass of its own (t1027). ONE producer, ONE origin: HTML maps
    // `width`/`height` on all of these to the dimension properties as a presentational hint.
    // ⚠ **`canvas` IS DELIBERATELY NOT HERE.** Its `width`/`height` attributes size the output
    // BITMAP — the element's natural size — and not the CSS dimension properties, which is the one
    // place HTML's dimension attributes do something else. It sat in this list and was invisible
    // because a second defect cancelled it exactly (see `apply_natural_sizes` in `manuk-page`).
    if !matches!(
        tag,
        "img"
            | "video"
            | "svg"
            | "object"
            | "embed"
            | "iframe"
            | "table"
            | "td"
            | "th"
            | "col"
            | "colgroup"
            | "hr"
            | "pre"
    ) {
        // ⚠ Not `return None` unconditionally any more: the `align` mapping above applies to tags
        // that carry no dimension attributes at all (`div`, `p`, `tr`, `tbody`), and returning here
        // would have thrown that declaration away for exactly the elements it exists for.
        return finish_hint_block(css, url_data, el);
    }
    let e = e0;
    for prop in ["width", "height"] {
        // W7.A1.b: an `<svg>`'s `width`/`height` are SVG <length>s, not HTML dimension attributes:
        // `width="1em"` (the icon idiom) is one em. The HTML grammar below reads only px / % / bare
        // numbers, so `1em` fell through as "no width", the svg filled its container, and a flex
        // item that held it measured at the 1e6 probe width (udriver /trips: the page laid out
        // 3,000,000 px wide and "Show more trips" sat at x=2.5M). Chrome: 20px font => 20x20.
        if tag == "svg" {
            if let Some(len) = e.attr(prop).and_then(svg_length_css) {
                css.push_str(&format!("{prop}:{len};"));
                continue;
            }
        }
        let Some(dim) = e.attr(prop).and_then(crate::parse_dimension_attr_dim) else {
            continue;
        };
        match dim {
            crate::Dim::Px(v) => css.push_str(&format!("{prop}:{v}px;")),
            crate::Dim::Percent(v) => css.push_str(&format!("{prop}:{v}%;")),
            // `parse_dimension_attr_dim` returns only the two above; anything else is not a
            // dimension attribute and must not be invented into one.
            _ => {}
        }
    }
    // ⚠⚠⚠ **`cellspacing` BELONGS HERE, FOR BOTH OF THE REASONS THIS FUNCTION EXISTS (t1364).**
    // It used to be written straight onto the computed style in a post-cascade pass, and that pass
    // got BOTH halves of the job wrong in the way a post-cascade pass always does:
    //
    //   * it set `border_spacing` and not `border_spacing_v`, because at that layer the shorthand
    //     is two fields and nothing makes you write the second one. As a DECLARATION it is one
    //     `border-spacing`, and the shorthand cannot forget its own vertical axis.
    //   * it beat the author. `<table cellspacing="0" style="border-spacing:6px">` is 66px tall in
    //     Chrome and was 48 here: a presentational hint is the LOWEST-priority author-origin
    //     declaration, so it must lose to a real rule, and a value assigned after the cascade
    //     cannot lose to anything.
    //
    // This is the same lesson, on the same function, as the `width`/`height` merge above — see the
    // `<iframe width=200 height=100 style="height:auto">` note at the old call site. Third time.
    if tag == "table" {
        if let Some(sp) = e.attr("cellspacing").and_then(crate::parse_dimension_attr) {
            css.push_str(&format!("border-spacing:{sp}px;"));
        }
    }
    // ⚠⚠ **AND `cellpadding` IS THE SAME DEFECT ONE FUNCTION AWAY — the second implementation.**
    // It lived in the same post-cascade pass and beat BOTH forms of author CSS, which is one worse
    // than `cellspacing` managed. Chrome-measured, `cellpadding="4"` on a table whose cell also has
    // a padding from elsewhere:
    //
    // ```text
    //                                              Chrome   before
    //   cellpadding="4" alone                        32       32     ← CONTROL: the hint applies
    //   + a `.pad9 td { padding: 9px }` RULE          42       32
    //   + an inline `style="padding:1px"`             26       32
    // ```
    //
    // It is declared on the TABLE and applies to the CELLS, so unlike every other hint here the
    // attribute is not on the element being cascaded — hence the walk. `border-spacing` is the
    // table's own property and `padding` is the cell's; both are hints of the table, which is the
    // only reason these two knobs read as one feature.
    if matches!(tag, "td" | "th") {
        let mut cur = el.dom.parent(node);
        while let Some(p) = cur {
            if el.dom.tag_name(p) == Some("table") {
                if let Some(cp) = el
                    .dom
                    .element(p)
                    .and_then(|t| t.attr("cellpadding"))
                    .and_then(crate::parse_dimension_attr)
                {
                    css.push_str(&format!("padding:{cp}px;"));
                }
                break;
            }
            cur = el.dom.parent(p);
        }
    }
    finish_hint_block(css, url_data, el)
}

/// Parse a collected hint string into a real declaration block at hint origin, or `None` when
/// nothing was collected. One helper because `presentational_hint_block` now has two exits.
fn finish_hint_block(
    css: String,
    url_data: &UrlExtraData,
    el: &StyloElement<'_>,
) -> Option<PropertyDeclarationBlock> {
    if css.is_empty() {
        return None;
    }
    Some(parse_style_attribute(
        &crate::bound_nesting(&css),
        url_data,
        None,
        qm_of(el.dom),
        CssRuleType::Style,
    ))
}

fn merge_ascending(ascending: &[(&PropertyDeclaration, Importance)]) -> PropertyDeclarationBlock {
    let mut merged = PropertyDeclarationBlock::new();
    for important_pass in [true, false] {
        for (decl, importance) in ascending.iter().rev() {
            if importance.important() != important_pass {
                continue;
            }
            // Keep the FIRST occurrence in this (descending) order — the highest-priority one.
            if merged.contains(decl.id()) {
                continue;
            }
            merged.push((*decl).clone(), *importance);
        }
    }
    merged
}

#[allow(clippy::too_many_arguments)]
fn no_anc_filter() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| crate::incr::env_on("MANUK_NO_MIN_INDEX_CACHE"))
}

fn cascade_one_element(
    stylist: &Stylist,
    index: &RuleIndex,
    candidates: &mut Vec<u32>,
    caches: &mut SelectorCaches,
    lock: &SharedRwLock,
    url_data: &UrlExtraData,
    guard: &SharedRwLockReadGuard<'_>,
    guards: &StylesheetGuards<'_>,
    el: &StyloElement<'_>,
    node: NodeId,
    parent_cv: &std::collections::HashMap<NodeId, ServoArc<ComputedValues>>,
    dom: &Dom,
    cq_active: bool,
    // **The ANIMATION cascade origin, and it is a slot rather than a rewrite.**
    //
    // CSS Cascade §6.2 puts animations above every author declaration and below `!important`
    // author ones. This vec is appended LAST to `ascending`, which `merge_ascending` reads in
    // reverse and therefore treats as the highest-priority normal declarations — exactly that
    // position. Empty for every element that is not animating, which is almost all of them, and an
    // empty slice costs one branch.
    //
    // ⚠ It is `&[PropertyDeclaration]` and not a block because `ascending` BORROWS its
    // declarations (see `merge_ascending`), so the storage has to outlive this call — the same
    // constraint that forces `inline_block` and `hint_block` to be parsed before the merge.
    anim_decls: &[PropertyDeclaration],
    inline_rewrites: &InlineRewrites,
) -> ServoArc<ComputedValues> {
    // Only the rules this element could possibly match — see `RuleIndex`. Everything below is
    // unchanged: each candidate is still fully matched by `matches_selector`, and winners are still
    // ordered by (specificity, source order).
    let mut winners: Vec<(
        u8,
        u16,
        u32,
        usize,
        ServoArc<stylo::shared_lock::Locked<PropertyDeclarationBlock>>,
    )> = Vec::new();
    index.candidates(dom, node, candidates);
    // ONE `MatchingContext` for the whole element, not one per candidate rule. `SelectorCaches` is a
    // real allocation (it is the ancestor/nth-index cache), and it was being built fresh for every
    // rule of every element — thrown away before it could cache anything, which is the exact
    // opposite of what a cache is for.
    let mut ctx = MatchingContext::new(
        MatchingMode::Normal,
        None,
        caches,
        qm_of(el.dom),
        NeedsSelectorFlags::No,
        MatchingForInvalidation::No,
    );
    let anc = index.anc.get_or_init(|| {
        index
            .rules
            .iter()
            .map(|r| anc_required_stylo(&r.sel))
            .collect()
    });
    let mut bloom: Option<crate::AncBloom> = None;
    let at = TreeScope::of(dom, node);
    let mut inner_tree: Vec<ServoArc<stylo::shared_lock::Locked<PropertyDeclarationBlock>>> =
        Vec::new();
    for &i in candidates.iter() {
        let r = &index.rules[i as usize];
        // A rule that names ancestors is skipped when one of them is nowhere above (the walk up would find none).
        let (req, n) = &anc[i as usize];
        let Some(reach) = reach_of(dom, &at, r.scope, r.origin_rank, &r.sel) else {
            continue;
        };
        // `::slotted()` names ancestors of the slot, not of this element: no filter for it.
        if *n > 0 && !no_anc_filter() && !matches!(reach, Reach::Slotted(_)) {
            let b = bloom.get_or_insert_with(|| crate::AncBloom::of_ancestors(dom, node, true));
            if !req[..*n as usize].iter().all(|&t| b.has(t)) {
                continue;
            }
        }
        if matches_reached(&r.sel, el, &mut ctx, reach) {
            // A rule nested under `@container` applies only if EVERY nesting level has a matching
            // condition (comma list within a level = OR — Stylo's `container_condition_matches`
            // semantics). On the unsized first pass (`!cq_active`) they are held off wholesale:
            // no layout has run, so the honest answer to "is the container ≥ 400px?" is unknown,
            // and unknown must never style (`to_bool(false)` — the same call Stylo makes).
            if !r.cq.is_empty() {
                if !cq_active {
                    continue;
                }
                let mut cq_flags = stylo::computed_value_flags::ComputedValueFlags::empty();
                let all_levels = r.cq.iter().all(|level| {
                    level.iter().any(|cond| {
                        cond.matches(stylist, *el, None, &mut cq_flags)
                            .to_bool(false)
                    })
                });
                if !all_levels {
                    continue;
                }
            }
            if reach.from_inner_tree() {
                inner_tree.push(r.block.clone());
            }
            winners.push((
                if reach.from_inner_tree() {
                    ORIGIN_INNER_TREE
                } else {
                    r.origin_rank
                },
                r.layer_rank,
                r.spec,
                r.order,
                r.block.clone(),
            ));
        }
    }
    // ORIGIN FIRST, then LAYER, then specificity, then document order (CSS Cascade §6). Sorting on
    // `(spec, order)` alone let the UA sheet's type selectors beat an author reset's `*`; sorting
    // without the layer term let a layer beat the unlayered rules it exists to lose to.
    winners.sort_by_key(|(rank, layer, spec, ord, _)| (*rank, *layer, *spec, *ord));

    // **The inline `style=` attribute needs the quirks verdict as much as a stylesheet does**, and it
    // is a SEPARATE parse: `StyloStylesheet::from_str` handles `<style>`/linked CSS, this handles the
    // attribute. Wiring only the first left `style="width: 100"` still dropped on a quirks page while
    // the same rule in a `<style>` block worked — and legacy markup, which is exactly the markup that
    // lands in quirks mode, is overwhelmingly inline-styled. `el.dom` is already in scope, so this is
    // a field read rather than another parameter.
    //
    // ⚠ Parsed HERE rather than inside the `if let` below because `ascending` BORROWS its
    // declarations (see `merge_ascending`), so this block must outlive the merge.
    let inline_block = el
        .dom
        .element(node)
        .and_then(|e| e.attr("style"))
        .map(|inline| {
            let inline = match inline_rewrites.get(&node) {
                Some(rewritten) => std::borrow::Cow::Borrowed(rewritten.as_str()),
                None => crate::bound_nesting(inline),
            };
            let inline = crate::cq_units::rewrite(&inline);
            let inline = crate::cq_units::expand_container_shorthand(&inline);
            parse_style_attribute(&inline, url_data, None, qm_of(el.dom), CssRuleType::Style)
        });

    // HTML's dimension attributes, at their own origin BELOW every author rule — see
    // `presentational_hint_block`. Parsed here for the same reason `inline_block` is: `ascending`
    // BORROWS its declarations, so this must outlive the merge.
    let hint_block = presentational_hint_block(el, node, url_data);

    // Inherit from the nearest element ancestor's ComputedValues (already computed, since
    // we cascade in preorder); the root inherits from the device defaults.
    let default = stylist.device().default_computed_values();
    let mut ancestor = el.dom.parent(node);
    let mut container_vars = None;
    let parent_style = loop {
        match ancestor {
            Some(p) => {
                if let Some(cv) = parent_cv.get(&p) {
                    container_vars = container_vars_block(el.store, p, cv, url_data, qm_of(el.dom));
                    break &**cv;
                }
                ancestor = el.dom.parent(p);
            }
            None => break default,
        }
    };

    // Collect the winning declarations in ASCENDING cascade priority. `merge_ascending` turns this
    // into the block shape `compute_for_declarations` actually contracts for — see its doc comment.
    let mut ascending: Vec<(&PropertyDeclaration, Importance)> = Vec::new();
    // ⚠⚠⚠ **THE HINT IS INSERTED AT ITS RANK, AND UNTIL t1364 IT WAS PREPENDED — WHICH PUT IT
    // BELOW THE UA SHEET.** The comment that used to stand here said so, and said why it was
    // harmless: *"our UA sheet declares no `width`/`height` on these seven tags … if one ever does
    // the UA value is the one a page cannot have asked for. `ORIGIN_PRES_HINT` names the intended
    // rank for the day the UA sheet grows one."*
    //
    // ⭐ **That day had already arrived and nothing announced it.** The UA sheet declares
    // `table { border-spacing: 2px }`, and the moment `cellspacing` became a hint declaration
    // rather than a post-cascade assignment, the prepend made the UA's 2px beat it — so
    // `<table cellspacing="0">` stayed 2px-spaced and the fix looked like it had done nothing.
    // The bound the old comment relied on was "the hint list and the UA sheet share no property",
    // which is a fact about two lists that are edited independently, i.e. not a bound at all.
    //
    // `winners` is sorted ascending by origin rank, so inserting at `ORIGIN_PRES_HINT` is a split
    // rather than a re-sort: everything below the hint's origin first, the hint, then everything
    // at or above it. This is CSS Cascade §6.4's placement — a presentational hint loses to every
    // real author rule and wins over the UA sheet.
    // Nothing else declares these names, so their place in the order is immaterial.
    if let Some(block) = &container_vars {
        for (decl, importance) in block.declaration_importance_iter() {
            ascending.push((decl, importance));
        }
    }
    for (rank, _, _, _, block) in &winners {
        if *rank >= ORIGIN_PRES_HINT {
            break;
        }
        for (decl, importance) in block.read_with(guard).declaration_importance_iter() {
            ascending.push((decl, importance));
        }
    }
    if let Some(block) = &hint_block {
        for (decl, importance) in block.declaration_importance_iter() {
            ascending.push((decl, importance));
        }
    }
    for (rank, _, _, _, block) in &winners {
        if *rank < ORIGIN_PRES_HINT {
            continue;
        }
        for (decl, importance) in block.read_with(guard).declaration_importance_iter() {
            ascending.push((decl, importance));
        }
    }
    // Inline `style=` wins over all matched rules — append its declarations last.
    if let Some(block) = &inline_block {
        for (decl, importance) in block.declaration_importance_iter() {
            ascending.push((decl, importance));
        }
    }
    // …and the animation origin above even that (CSS Cascade §6.2) — see `anim_decls`.
    for decl in anim_decls {
        ascending.push((decl, Importance::Normal));
    }
    // An inner tree context's `!important` beats the outer tree's, inline included.
    for block in &inner_tree {
        for (decl, importance) in block.read_with(guard).declaration_importance_iter() {
            if importance.important() {
                ascending.push((decl, importance));
            }
        }
    }
    let merged_arc = ServoArc::new(lock.wrap(merge_ascending(&ascending)));

    stylist.compute_for_declarations::<StyloElement>(guards, parent_style, merged_arc)
}

/// Does this engine actually honour `condition`? — the ONE answer, for both `@supports` and
/// `CSS.supports()`.
///
/// **The bug this exists to delete.** `@supports` has been honest since tick 276, because the
/// cascade asks Stylo and Stylo really parses the condition: `@supports (notaproperty: 1)` and
/// `@supports (container-type: inline-size)` both correctly fail to apply. `CSS.supports()` — the
/// JS half of the identical question — was a literal `return true`. So the two disagreed about the
/// same declaration, and the JS one was wrong in the direction that hurts: a page asking
/// `CSS.supports('container-type: inline-size')` was told **yes**, took its modern-layout branch,
/// and rendered it against a property this engine ignores. A "no" would have kept the fallback and
/// the page would have looked right.
///
/// **Why it is answered by PARSING A STYLESHEET rather than by a lookup table.** The temptation is a
/// list of supported properties. A list is a second source of truth: it is right the day it is
/// written and wrong the first time the engine gains or loses a property, and nothing makes it fail
/// loudly when it drifts. Instead this builds `@supports <condition> { ... }`, hands it to the same
/// `StyloStylesheet::from_str` the cascade uses, and reads back the `enabled` flag Stylo itself
/// computed. There is no second evaluator to keep in step — it is the *same* one, reached by a
/// different door.
///
/// **A measured caveat, pinned here so nobody re-derives it.** Some properties sit behind Stylo
/// runtime prefs that `Page::load` turns on — `display: grid` is one. Called from a bare unit test
/// with those prefs unset this returns `false` for grid; called from a loaded page it returns
/// `true`, and so does the cascade. The two agree *in every context where `CSS.supports` actually
/// exists*, because JS only runs inside a page — which is why `G_CSS_SUPPORTS` asserts the
/// agreement from inside a real `Page::load`, and why the unit tests below stay off pref-gated
/// properties rather than pinning a configuration the browser never runs in.
/// ⚠⚠⚠ **`el.style.backgroundPosition` MUST BE THE *SERIALIZED* VALUE, AND WE ECHOED THE AUTHOR'S
/// TEXT.**
///
/// CSSOM's `getPropertyValue` returns *"the result of serializing the declaration's value"* — a
/// normal form, not the bytes the author typed. `el.style` is built over the `style` **attribute**,
/// so `style="background-position: 5% .5%"` read back as `"5% .5%"` where every browser says
/// `"5% 0.5%"`. Measured, on WPT's own `serialize-values.html`:
///
/// ```text
///                                   Chrome                        ours (before)
///   background-position: 5% .5%     "5% 0.5%"                     "5% .5%"
///   background-position: 5% -0px    "5% 0px"                      "5% -0px"
///   background-image: url(http://…) "url(\"http://…\")"           "url(http://…)"
/// ```
///
/// **Why this is a Stylo call and not a regex.** t1220 sized this family at 164 subtests and refused
/// the obvious fix in advance: *"a targeted 'prepend 0 to a leading dot' fix would pass all 164 and
/// be a band-aid — `el.style` does not SERIALIZE values at all, it ECHOES them, and every other
/// CSSOM normalisation (unit case, colour form, shorthand ordering) is silently wrong the same
/// way."* That refusal is honoured here: the value is round-tripped through **Stylo's own parser and
/// its own serializer**, so the normal form is whatever the cascade would agree it is, for every
/// property at once — the leading zero, the quoted URL and the negative zero all fall out of it, and
/// so do the normalisations nobody has thought to test yet.
///
/// It is the same discipline `supports_condition` above is built on, and for the same reason: three
/// surfaces that answer questions about one declaration (`@supports`, `CSS.supports()`, `el.style`)
/// must share **one** evaluator, or they drift apart depending on which one a page asks first.
///
/// **Returns `None` when the declaration does not parse**, which the caller must treat as *"leave it
/// alone"* rather than *"it is empty"* — a custom property (`--x`) has no grammar to normalise
/// against, and an invalid declaration is not this function's to delete.
pub fn serialize_declaration(property: &str, value: &str) -> Option<String> {
    // A `{`/`}` would close the declaration block; a `;` would start a second declaration and let
    // the answer come from a property nobody asked about.
    if property.is_empty() || property.starts_with("--") || value.is_empty() {
        return None;
    }
    if property.contains([':', ';', '{', '}']) || value.contains(['{', '}']) {
        return None;
    }
    // ── ⚠⚠⚠ **`appearance` IS `engine="gecko"` IN STYLO'S SERVO BUILD, AND THIS ENGINE RENDERS IT
    //    ANYWAY** — so Stylo declines the declaration below and the CSSOM silently dropped a
    //    property the MARKUP path honours. Measured, a `<select>` with one `alpha` option:
    //
    //    ```text
    //      <select>                                  56px
    //      <select style="appearance:none">          39px   ← the dropdown-arrow reserve is dropped
    //      <select style="-webkit-appearance:none">  39px
    //      el.style.appearance = 'none'              56px   ← same declaration, NO effect
    //    ```
    //
    //    `appearance:none` on a `<select>` is how every custom dropdown on the web is built, and
    //    every CSS-in-JS runtime and inline-`style` framework sets it through exactly the path that
    //    did nothing. The cascade already parses it (`manuk_css::appearance_from_keyword`, reached
    //    from the MinimalCascade that `stylo_engine` copies `appearance` out of); this is the same
    //    keyword set, so the two cannot disagree about which values are valid.
    //
    //    ⚠ The SPECIFIED value is echoed back, not the computed one — CSSOM's inline declaration
    //    reports what the author wrote. `textfield` reads back as `textfield` even though it
    //    COMPUTES to `auto` here, which is the correct split between the two surfaces.
    if matches!(
        property.to_ascii_lowercase().as_str(),
        "appearance" | "-webkit-appearance"
    ) {
        let v = value.trim().to_ascii_lowercase();
        return crate::appearance_from_keyword(&v).map(|_| v);
    }
    // The same pref set `supports_condition` uses, for the same reason: a serializer configured
    // differently from the parser that cascades would normalise a property the cascade drops.
    stylo_static_prefs::set_pref!("layout.grid.enabled", true);
    stylo_static_prefs::set_pref!("layout.container-queries.enabled", true);
    stylo_static_prefs::set_pref!("layout.unimplemented", true);
    stylo_static_prefs::set_pref!("layout.css.contrast-color.enabled", true);
    // ⚠⚠⚠ **`writing-mode` IS GATED TOO, AND ITS GATE IS WHY THE PROPERTY WAS INVISIBLE RATHER
    // THAN UNIMPLEMENTED.** `longhands.toml` marks it `servo_pref = "layout.writing-mode.enabled"`,
    // default FALSE, so the servo build dropped `writing-mode: vertical-rl` **at parse time**:
    // every computed value said `horizontal-tb`, `cv.writing_mode` was empty, and Stylo therefore
    // also mapped every LOGICAL declaration (`inline-size`, `margin-block-start`) onto the
    // horizontal physical field. The engine was not missing a feature; it was being told the page
    // had not asked for one. Same shape as `layout.grid.enabled` above, and found the same way —
    // by the computed value reading the initial value on a page that plainly set it.
    stylo_static_prefs::set_pref!("layout.writing-mode.enabled", true);

    let url = ::url::Url::parse("about:manuk").ok()?;
    let url_data = UrlExtraData(ServoArc::new(url));
    let block = parse_style_attribute(
        &crate::bound_nesting(&format!("{property}:{value}")),
        &url_data,
        None,
        QuirksMode::NoQuirks,
        CssRuleType::Style,
    );
    let id = stylo::properties::PropertyId::parse_enabled_for_all_content(property).ok()?;
    let mut out = String::new();
    block.property_value_to_css(&id, &mut out).ok()?;
    // An empty serialization means Stylo did not keep the declaration (an unsupported property, or a
    // value it declined). Echoing the author's text is the honest answer there — this function
    // normalises what the engine understands and refuses to invent a normal form for the rest.
    (!out.is_empty()).then_some(out)
}

/// ⚠⚠⚠ **A SHORTHAND SETS ITS LONGHANDS — that is what "shorthand" MEANS, and `el.style` never did
/// it.** Expand `property: value` into the `(longhand, serialized-value)` pairs it sets; empty for a
/// property that is not a shorthand, or a value the engine declines.
///
/// CSSOM §6.7 defines the IDL attribute for every *supported* property as a read of that property's
/// value from the declaration block, and the block's own setter for a shorthand *"sets the longhand
/// properties"*. So after `el.style.margin = '1px 2px'`, `el.style.marginTop` is `'1px'` in every
/// browser. Ours stored the author's declaration verbatim and answered `''` for every longhand of
/// every shorthand — `margin`, `padding`, `border`, `background`, `flex`, `grid`, `gap`, `font`,
/// `inset`, `place-items` — which is most of what a page writes.
///
/// This is the same seam as [`serialize_declaration`] and it reuses its block: Stylo's parser has
/// **already** expanded the shorthand by the time `parse_style_attribute` returns, so the longhand
/// values are sitting in the block waiting to be asked for. What was missing was the question, and
/// the way to enumerate it — `ShorthandId::longhands()`.
///
/// ⚠ Serialising each longhand through `property_value_to_css` (rather than reading the declaration
/// out of the block directly) keeps this on ONE code path with `serialize_declaration`: the value a
/// longhand read returns must be byte-identical whether the author wrote the longhand or the
/// shorthand, and two serialisers cannot promise that.
pub fn expand_declaration(property: &str, value: &str) -> Vec<(String, String)> {
    if property.is_empty() || property.starts_with("--") || value.is_empty() {
        return Vec::new();
    }
    if property.contains([':', ';', '{', '}']) || value.contains(['{', '}']) {
        return Vec::new();
    }
    // The same pref set the parser and `serialize_declaration` use — a shorthand expanded under a
    // different configuration from the one that cascades would report longhands the cascade drops.
    stylo_static_prefs::set_pref!("layout.grid.enabled", true);
    stylo_static_prefs::set_pref!("layout.container-queries.enabled", true);
    stylo_static_prefs::set_pref!("layout.unimplemented", true);
    stylo_static_prefs::set_pref!("layout.css.contrast-color.enabled", true);
    // ⚠⚠⚠ **`writing-mode` IS GATED TOO, AND ITS GATE IS WHY THE PROPERTY WAS INVISIBLE RATHER
    // THAN UNIMPLEMENTED.** `longhands.toml` marks it `servo_pref = "layout.writing-mode.enabled"`,
    // default FALSE, so the servo build dropped `writing-mode: vertical-rl` **at parse time**:
    // every computed value said `horizontal-tb`, `cv.writing_mode` was empty, and Stylo therefore
    // also mapped every LOGICAL declaration (`inline-size`, `margin-block-start`) onto the
    // horizontal physical field. The engine was not missing a feature; it was being told the page
    // had not asked for one. Same shape as `layout.grid.enabled` above, and found the same way —
    // by the computed value reading the initial value on a page that plainly set it.
    stylo_static_prefs::set_pref!("layout.writing-mode.enabled", true);

    let Ok(id) = stylo::properties::PropertyId::parse_enabled_for_all_content(property) else {
        return Vec::new();
    };
    let Ok(shorthand) = id.as_shorthand() else {
        // A longhand already answers through `serialize_declaration`; expanding it would be the
        // same value under the same name, so there is nothing to add and a caller that merges this
        // in cannot accidentally shadow the author's own declaration.
        return Vec::new();
    };
    let Ok(url) = ::url::Url::parse("about:manuk") else {
        return Vec::new();
    };
    let url_data = UrlExtraData(ServoArc::new(url));
    let block = parse_style_attribute(
        &crate::bound_nesting(&format!("{property}:{value}")),
        &url_data,
        None,
        QuirksMode::NoQuirks,
        CssRuleType::Style,
    );
    let mut out = Vec::new();
    for longhand in shorthand.longhands() {
        let ncp = stylo::properties::NonCustomPropertyId::from(longhand);
        let mut v = String::new();
        if block
            .property_value_to_css(&ncp.to_property_id(), &mut v)
            .is_ok()
            && !v.is_empty()
        {
            out.push((ncp.name().to_string(), v));
        }
    }
    out
}

pub fn supports_condition(condition: &str) -> bool {
    // A condition containing a block delimiter could otherwise close the `@supports` block and
    // inject rules, which would make the probe answer a question nobody asked.
    if condition.is_empty()
        || condition.contains('{')
        || condition.contains('}')
        || crate::nests_too_deep(condition)
    {
        return false;
    }
    // Stylo refuses cq units; the cascade takes them (`cq_units`), so judge their viewport twin.
    let condition = &*crate::cq_units::as_viewport(condition);
    // The same pref set the cascade flips (see `cascade_via_stylo_sized`) — `@supports` must
    // answer from the SAME parser configuration the cascade styles with, or the answer here and
    // the behaviour there disagree depending on which ran first (a global pref set only on the
    // cascade path made this function's verdict order-dependent).
    stylo_static_prefs::set_pref!("layout.grid.enabled", true);
    stylo_static_prefs::set_pref!("layout.container-queries.enabled", true);
    stylo_static_prefs::set_pref!("layout.unimplemented", true);
    stylo_static_prefs::set_pref!("layout.css.contrast-color.enabled", true);
    // ⚠⚠⚠ **`writing-mode` IS GATED TOO, AND ITS GATE IS WHY THE PROPERTY WAS INVISIBLE RATHER
    // THAN UNIMPLEMENTED.** `longhands.toml` marks it `servo_pref = "layout.writing-mode.enabled"`,
    // default FALSE, so the servo build dropped `writing-mode: vertical-rl` **at parse time**:
    // every computed value said `horizontal-tb`, `cv.writing_mode` was empty, and Stylo therefore
    // also mapped every LOGICAL declaration (`inline-size`, `margin-block-start`) onto the
    // horizontal physical field. The engine was not missing a feature; it was being told the page
    // had not asked for one. Same shape as `layout.grid.enabled` above, and found the same way —
    // by the computed value reading the initial value on a page that plainly set it.
    stylo_static_prefs::set_pref!("layout.writing-mode.enabled", true);

    // `CSS.supports(cond)` takes a <supports-condition>, but every browser also accepts a bare
    // declaration (`CSS.supports('display: flex')`). Wrap only when the caller did not, and leave
    // compound conditions (`(a) and (b)`, `not (a)`) alone.
    let trimmed = condition.trim();
    // ── ⚠⚠⚠ **`appearance` AGAIN, AND `CSS.supports` MUST DESCRIBE *THIS* ENGINE (t1180).** Stylo's
    //    servo build has the property as `engine="gecko"` and would answer NO, while this engine
    //    genuinely renders it — a `<select>` with `appearance:none` measures 39px against 56px. An
    //    honest `no` for a capability we HAVE is the mirror of the false `yes` that rule was written
    //    about, and it is what made `el.style.appearance = 'none'` a silent no-op: the setter
    //    validates through here first.
    //
    //    ⚠ Bare declarations only. A COMPOUND condition mentioning `appearance` still falls through
    //    to Stylo and answers `false` — narrower than the truth, and the direction this file
    //    prefers when it cannot be exact.
    {
        let bare = trimmed
            .strip_prefix('(')
            .and_then(|t| t.strip_suffix(')'))
            .unwrap_or(trimmed);
        if let Some((prop, val)) = bare.split_once(':') {
            if matches!(
                prop.trim().to_ascii_lowercase().as_str(),
                "appearance" | "-webkit-appearance"
            ) {
                return crate::appearance_from_keyword(val.trim()).is_some();
            }
        }
    }
    let wrapped = if trimmed.starts_with('(') || trimmed.starts_with("not ") {
        trimmed.to_string()
    } else {
        format!("({trimmed})")
    };

    let source = format!("@supports {wrapped} {{ manukprobe {{ color: red; }} }}");

    let lock = SharedRwLock::new();
    let Ok(url) = ::url::Url::parse("about:manuk") else {
        return false;
    };
    let url_data = UrlExtraData(ServoArc::new(url));
    let media = ServoArc::new(lock.wrap(MediaList::empty()));
    let parsed = StyloStylesheet::from_str(
        &source,
        url_data,
        Origin::Author,
        media,
        lock.clone(),
        None,
        None,
        QuirksMode::NoQuirks,
        AllowImportRules::No,
    );

    let guard = lock.read();
    // A condition Stylo could not parse produces no `@supports` rule at all — which is a "no", not
    // an error, exactly as the spec's "return false" for an unparseable condition.
    parsed
        .contents
        .read_with(&guard)
        .rules(&guard)
        .iter()
        .find_map(|rule| match rule {
            // Stylo's `enabled` answers *"does this parse?"*. That is the right question for every
            // property except the ones we made parseable on purpose — see `honest_supports`.
            CssRule::Supports(s) => Some(honest_supports(&s.condition).unwrap_or(s.enabled)),
            _ => None,
        })
        .unwrap_or(false)
}

/// **The 31 properties `layout.unimplemented` ungates that this engine does NOT render.**
///
/// Stylo's servo build hides 35 longhands behind one shared pref. The cascade flips it on because
/// **four** of them are real here — `user-select`, `color-scheme`, `mask-image`, `text-overflow` —
/// and Stylo drops those at parse time otherwise. The flip's comment claimed the rest were
/// harmless: *"we consume a fixed set of computed values via explicit `clone_*` calls, so enabling
/// the other properties it also ungates changes nothing we read."* **`@supports` reads them**, and
/// so does `CSS.supports()`, because both answer *"does this parse?"*.
///
/// Which four are honest was **measured, not recalled**: a property counts only if it reaches a
/// `ComputedStyle` field. Three of the four arrive through the MinimalCascade recovery block rather
/// than a `clone_*` accessor, which is why grepping for `clone_*` under-counts them.
///
/// **The list is a denylist rather than an allowlist deliberately.** A new property Stylo adds
/// behind this pref should default to *unsupported* — the failure mode of a missing denylist entry
/// is a false "yes", which throws away a page's fallback; the failure mode of a stale one is a
/// false "no", which keeps a working page. When one of these is genuinely implemented, delete its
/// line here and `G_SUPPORTS_HONESTY` will hold the new answer.
const PARSE_ONLY_LONGHANDS: &[&str] = &[
    "animation-composition",
    "animation-range-end",
    "animation-range-start",
    "animation-timeline",
    "contain",
    // ── **THE SHORTHANDS WERE MISSED WHILE ALL EIGHT OF THEIR LONGHANDS WERE LISTED** (surface
    // audit #34, tick 679). `CSS.supports('corner-shape','squircle')` answered **true** and
    // `getComputedStyle(el).cornerShape` is `undefined`; same for `mask-position` against
    // `mask-position-x`/`-y` below. This list names LONGHANDS, `honest_supports` subtracts what it
    // names, and a page asks about whichever spelling it uses — so listing every longhand of a
    // property and not the shorthand leaves the false YES fully intact for the spelling authors
    // actually write.
    //
    // **The rule, stated so it can be applied rather than remembered: a shorthand must answer NO iff
    // EVERY one of its longhands is parse-only.** `mask` deliberately does NOT qualify — `mask-image`
    // is real (the icon-mask paint phase reads it), so `mask` is partly implemented and answering no
    // would be a false NO, which costs a page its enhancement branch just as surely.
    //
    // This is "one rule, N implementations — fix one, GREP FOR THE OTHER", which is now the ninth
    // time that class has fired here.
    "corner-shape",
    "mask-position",
    "corner-bottom-left-shape",
    "corner-bottom-right-shape",
    "corner-end-end-shape",
    "corner-end-start-shape",
    "corner-start-end-shape",
    "corner-start-start-shape",
    "corner-top-left-shape",
    "corner-top-right-shape",
    "counter-increment",
    "counter-reset",
    "mask-clip",
    "mask-composite",
    "mask-mode",
    "mask-origin",
    "mask-position-x",
    "mask-position-y",
    "mask-repeat",
    "mask-size",
    "mask-type",
    "offset-path",
    "position-area",
    "position-try-fallbacks",
    "view-transition-class",
    "view-transition-name",
    // `zoom` LEFT THIS LIST at tick 601, and it is the first entry to leave for the OPPOSITE
    // reason to the rest: it was never unimplemented. **Stylo applies it inside its own length
    // computation** (`effective_zoom`), so it works without this engine reading a `zoom` field at
    // all — measured end to end: a `zoom: 2` 50px box lays out at 100px, its `font-size: 10px`
    // computes to 20px, and a 20px CHILD comes out at 40px, which is inheritance behaving too.
    // Denying it was a FALSE NO, and a false no costs a page its enhancement branch just as surely
    // as a false yes costs it a fallback.
];

/// **Properties Stylo's servo build parses NATIVELY and this engine still does not render.**
///
/// t576 closed this defect for the 35 longhands behind the `layout.unimplemented` pref, and scoped the
/// fix to that pref's property set — which was the shape of the bug as it presented, and one category
/// too narrow. **The general defect is "Stylo parses it, we never consume it, and `@supports` says
/// yes"**, and the pref is only one reason a property can land in that state. These need no pref at
/// all: Stylo computes them correctly and nothing reads the result.
///
/// Found by surface audit #32 (t588) pulling the Blink use counters, and each verified here by all
/// three routes a computed value can reach us — no `clone_*` in `stylo_map.rs`, no `ComputedStyle`
/// field, and no entry in the MinimalCascade recovery block:
///
/// | property | % of page loads |
/// |---|---|
/// | `filter` | **51.9%** |
/// | `clip-path` | **43.8%** |
/// | `backdrop-filter` | 34.3% |
/// | `isolation` | 18.0% |
/// | `mix-blend-mode` | 12.9% |
/// | `writing-mode` | 8.3% (+5.4% prefixed) |
///
/// `filter` is the expensive one to get wrong: **there is no cascade-level workaround for a blur**, so
/// a page told yes drops the opaque fallback it shipped for engines that cannot blur and puts its text
/// unreadably over a photograph — the exact scenario t576 was written about, still live, one category
/// over. Delete a line here the moment its property is genuinely rendered; `G_SUPPORTS_HONESTY` holds
/// the answer either way.
const UNRENDERED_LONGHANDS: &[&str] = &[
    // `text-justify` JOINED at tick 601, found by the same probe that freed `zoom`. Stylo's servo
    // build parses it natively and nothing in this engine reads it — the t591 category exactly.
    // One probe, two corrections, in OPPOSITE directions.
    "text-justify",
    // `filter` LEFT THIS LIST at tick 592 — it is rendered now (`stylo_map` reads the computed
    // list, `manuk-paint` runs the pipeline over an offscreen group). The list is meant to shorten
    // exactly this way, one entry per landed capability, each with its own evidence.
    //
    // `backdrop-filter` LEFT at tick 595 — the last member of the visual-effects bundle, and the
    // one that genuinely needed the new input rather than a new field. This list is now down to the
    // three properties that really are unread.
    //
    // `clip-path` LEFT at tick 593 — the four basic shapes (`inset`/`circle`/`ellipse`/`polygon`)
    // clip the group's offscreen surface. `path()`/`shape()`/`url()` still do not, which is a
    // narrower "no" than this list can express: `@supports (clip-path: circle(50%))` is now honestly
    // yes and `@supports (clip-path: path(...))` is honestly-yes-but-unrendered. Taking the yes is
    // the right trade — the basic shapes are what pages branch on.
    // `writing-mode` LEFT THIS LIST at tick 1343 — a vertical mode now transposes the subtree and
    // paints its glyphs sideways (`manuk_layout::writing_mode`, `G_WRITING_MODE`), so the honest
    // answer flipped. `text-orientation` STAYS: `mixed` is what the transposition implements and
    // `upright` (the ideographic setting) is not, so a page that branches on `text-orientation`
    // would still be told yes about something it cannot have.
    "isolation",
    "text-orientation",
];

/// A declaration that no engine supports, substituted for a parse-only one so that **Stylo** — not
/// hand-rolled boolean logic — resolves the surrounding `and`/`or`/`not`.
const NEVER_SUPPORTED: &str = "-manuk-not-a-property: 1";

/// The twin of [`NEVER_SUPPORTED`], for a property we DO render that Stylo's servo build cannot
/// parse at all. Same trick, opposite sign: substitute a declaration Stylo certainly supports and
/// let Stylo compose the surrounding `and`/`or`/`not`.
const ALWAYS_SUPPORTED: &str = "color: red";

/// **THE MISSING OPPOSITE OF [`PARSE_ONLY_LONGHANDS`] — properties this engine RENDERS and Stylo's
/// servo build cannot parse, so `@supports` and `CSS.supports()` answered a false NO.**
///
/// The denylist above subtracts properties the `layout.unimplemented` pref made *parseable* but
/// which we do not render. This list adds back the mirror-image case: `engine="gecko"` properties
/// that stylo 0.19's servo build **drops at parse time**, which this engine recovers through the
/// `MinimalCascade` merge (see the merge block in `cascade_via_stylo_sized`). Stylo cannot answer
/// for them at all, so its verdict is not merely wrong — it is uninformed.
///
/// ⚠ **A false NO is not the harmless direction here.** It is the *precondition* for validating
/// `el.style`'s setter through this seam (tick 1177): the moment the setter rejects what
/// `CSS.supports` denies, every property on this list becomes a **silent no-op** —
/// `el.style.webkitLineClamp = 3` would delete a capability this project shipped and gated. That is
/// why this tick comes first and separately.
///
/// **THE ENTRY CRITERION IS MECHANICAL, NOT A JUDGEMENT.** A property belongs here iff BOTH:
///
///  1. it reaches a `ComputedStyle` field through the `MinimalCascade` recovery merge, and
///  2. its `CONSTELLATION.tsv` row says `gated`, with the gate named.
///
/// Measured by asking the engine about **its own computed value** — `CSS.supports(p, cs[p])` over
/// every property the computed snapshot answers to (139 of them), which needs no expectation column
/// and so cannot repeat t1177's error of writing *Chrome's* answer into a question about *this*
/// engine. Four came back false, and they are these four. `text-wrap`,
/// `-webkit-box-orient` and `anchor-name` also answer false and are deliberately **absent**: the
/// constellation says `missing`/`unknown` for all four, so their NO is honest and must stay.
///
/// `-webkit-line-clamp` is the fifth and is here on criterion 1 alone — it is recovered by the
/// merge (`cs.line_clamp = m.line_clamp`) and consumed by layout, but it never reaches the computed
/// snapshot, so the self-calibrating probe reported it ABSENT rather than false. Its evidence is
/// `line_clamp_recovers_through_the_stylo_cascade` in this file.
const RECOVERED_LONGHANDS: &[&str] = &[
    // gated: G_SCROLLBAR_THEME — both are `engine="gecko"` in stylo 0.19 (tick 469).
    "scrollbar-width",
    "scrollbar-color",
    // gated: G_SCROLLBAR_GUTTER — same `engine="gecko"` family, and unlike its two siblings this
    // one is RENDERED, not just reflected: the honest `@supports` answer changed with the layout.
    "scrollbar-gutter",
    // gated: G_SCROLL_SNAP — recovered into the Stylo path like `text-overflow` (tick 266).
    "scroll-snap-type",
    "scroll-snap-align",
    // Rendered since tick 413; recovered at `stylo_engine.rs` `cs.line_clamp = m.line_clamp`.
    // Both spellings, because a page asks with whichever it writes (the shorthand lesson the
    // denylist above learned the hard way in surface audit #34).
    "-webkit-line-clamp",
    "line-clamp",
    // gated: fl_h13a_data_url_scripts — FL.H1.3.a. `hidden` is rendered (approximated as
    // `visibility:hidden`); instagram.com only removes its server-rendered
    // `content-visibility:hidden` when `CSS.supports` says yes, so a NO left the page blank.
    // `auto` is not modelled and stays a NO (see `recovered_value_valid`).
    "content-visibility",
];

/// **The value half — because a property name alone is not a capability claim.**
///
/// `CSS.supports('scrollbar-width', 'banana')` must stay **false**, or the allowlist trades one
/// dishonest answer for another: a blanket YES on the property name is exactly the t1177 lie
/// (`el.style.color = "yelow"` sticks) moved one layer down, and it would be *worse* here because
/// the whole point of this list is to be trusted by a setter.
///
/// Written out rather than routed through `apply_declaration`, deliberately: those arms are
/// **lenient by design** (`-webkit-line-clamp`'s own comment says *"`none`/`0`/garbage →
/// unclamped"*), because a cascade must not abort a page over a bad value. A `supports` answer has
/// the opposite duty — it must say no. Reusing the lenient parser would have made every value
/// valid, which is the failure this function exists to prevent.
fn recovered_value_valid(prop: &str, value: &str) -> bool {
    let v = value.trim();
    if v.is_empty() {
        return false;
    }
    // CSS-wide keywords are valid on every property, and a page really does write
    // `@supports (scrollbar-width: initial)`.
    if ["initial", "inherit", "unset", "revert", "revert-layer"]
        .iter()
        .any(|k| v.eq_ignore_ascii_case(k))
    {
        return true;
    }
    let toks: Vec<&str> = v.split_ascii_whitespace().collect();
    match prop.to_ascii_lowercase().as_str() {
        "scrollbar-width" => {
            toks.len() == 1
                && ["auto", "thin", "none"]
                    .iter()
                    .any(|k| toks[0].eq_ignore_ascii_case(k))
        }
        // `auto | stable | stable both-edges`. `both-edges` is a MODIFIER, so alone it is invalid —
        // `@supports (scrollbar-gutter: both-edges)` must answer no, or the allowlist trades one
        // dishonest answer for another.
        "scrollbar-gutter" => match toks.len() {
            1 => ["auto", "stable"]
                .iter()
                .any(|k| toks[0].eq_ignore_ascii_case(k)),
            2 => {
                (toks[0].eq_ignore_ascii_case("stable")
                    && toks[1].eq_ignore_ascii_case("both-edges"))
                    || (toks[0].eq_ignore_ascii_case("both-edges")
                        && toks[1].eq_ignore_ascii_case("stable"))
            }
            _ => false,
        },
        // `auto`, or exactly TWO colours (thumb then track).
        "scrollbar-color" => {
            (toks.len() == 1 && toks[0].eq_ignore_ascii_case("auto"))
                || (parse_color_count(v) == Some(2))
        }
        // `none`, or an axis with an optional strictness keyword.
        "scroll-snap-type" => match toks.len() {
            1 => ["none", "x", "y", "block", "inline", "both"]
                .iter()
                .any(|k| toks[0].eq_ignore_ascii_case(k)),
            2 => {
                ["x", "y", "block", "inline", "both"]
                    .iter()
                    .any(|k| toks[0].eq_ignore_ascii_case(k))
                    && ["mandatory", "proximity"]
                        .iter()
                        .any(|k| toks[1].eq_ignore_ascii_case(k))
            }
            _ => false,
        },
        // One or two of the alignment keywords (block then inline).
        "scroll-snap-align" => {
            !toks.is_empty()
                && toks.len() <= 2
                && toks.iter().all(|t| {
                    ["none", "start", "end", "center"]
                        .iter()
                        .any(|k| t.eq_ignore_ascii_case(k))
                })
        }
        "content-visibility" => {
            toks.len() == 1
                && ["visible", "hidden"]
                    .iter()
                    .any(|k| toks[0].eq_ignore_ascii_case(k))
        }
        // `none` or a positive `<integer>` — the authored form, and all layout consumes.
        "-webkit-line-clamp" | "line-clamp" => {
            toks.len() == 1
                && (toks[0].eq_ignore_ascii_case("none")
                    || toks[0].parse::<u16>().is_ok_and(|n| n >= 1))
        }
        // A property reached this function without a value grammar. Answering YES would be the
        // blanket lie this function exists to prevent, so the safe direction is NO — and
        // `G_SUPPORTS_HONESTY` names every member of the list, so a new entry without a rule here
        // fails loudly rather than silently answering false forever.
        _ => false,
    }
}

/// How many of `s`'s whitespace-separated groups are colours Stylo can parse — `None` if any group
/// is not. Used only by `scrollbar-color`, which takes exactly two. Functional notation
/// (`rgb(255 0 0)`) contains spaces, so the split is on top-level whitespace, not every space.
fn parse_color_count(s: &str) -> Option<usize> {
    let mut n = 0usize;
    let mut depth = 0i32;
    let mut cur = String::new();
    let flush = |cur: &mut String, n: &mut usize| -> bool {
        if cur.trim().is_empty() {
            return true;
        }
        let ok = supports_condition(&format!("color: {}", cur.trim()));
        cur.clear();
        if ok {
            *n += 1;
        }
        ok
    };
    for c in s.chars() {
        match c {
            '(' => {
                depth += 1;
                cur.push(c);
            }
            ')' => {
                depth -= 1;
                cur.push(c);
            }
            ' ' | '\t' if depth == 0 => {
                if !flush(&mut cur, &mut n) {
                    return None;
                }
            }
            _ => cur.push(c),
        }
    }
    if !flush(&mut cur, &mut n) {
        return None;
    }
    Some(n)
}

/// **The honest verdict for an `@supports` condition, or `None` when Stylo's own is already right.**
///
/// The whole difficulty is composition: `not (backdrop-filter: blur(1px))` must be **true** while
/// `(backdrop-filter: blur(1px))` must be **false**, and a filter that merely asks *"does the text
/// mention a banned property?"* gets that exactly backwards. So nothing here evaluates anything:
/// the condition tree is **rewritten** — every declaration naming a parse-only property becomes
/// [`NEVER_SUPPORTED`] — and the rewrite is handed back to Stylo, which already knows how `and`,
/// `or` and `not` compose. `None` means the rewrite changed nothing, so Stylo's answer stands and
/// no second parse is paid for.
///
/// Depth-bounded: a condition is untrusted input and a stack overflow in the cascade is Bar 0.
fn honest_supports(cond: &stylo::stylesheets::supports_rule::SupportsCondition) -> Option<bool> {
    let (rewritten, changed) = rewrite_parse_only(cond, 0);
    if !changed {
        return None;
    }
    use style_traits::ToCss;
    Some(supports_condition(&rewritten.to_css_string()))
}

/// MinimalCascade has no custom properties: a `var()` background is parsed here, once they are known.
fn recovered_backgrounds(
    m: &crate::ComputedStyle,
    props: &[(std::sync::Arc<str>, std::sync::Arc<str>)],
) -> Vec<crate::BackgroundImage> {
    match &m.background_var {
        Some(v) => resolve_vars(v, props, 0)
            .map(|v| crate::parse_background_images(&v))
            .unwrap_or_default(),
        None => m.background_images.clone(),
    }
}

/// Moved to [`crate::css_vars`] so the non-stylo build (svg_style in manuk-page) can use it too.
pub use crate::css_vars::resolve_vars;

/// Replace every declaration naming a [`PARSE_ONLY_LONGHANDS`] property with [`NEVER_SUPPORTED`],
/// reporting whether anything changed.
fn rewrite_parse_only(
    cond: &stylo::stylesheets::supports_rule::SupportsCondition,
    depth: u32,
) -> (stylo::stylesheets::supports_rule::SupportsCondition, bool) {
    use stylo::stylesheets::supports_rule::{Declaration, SupportsCondition as SC};
    if depth > 32 {
        return (cond.clone(), false);
    }
    match cond {
        SC::Declaration(d) => {
            // `Declaration` holds the raw `prop: value` slice; the property is everything before
            // the first colon. Compared case-insensitively, as CSS property names are.
            let name = d.0.split(':').next().unwrap_or("").trim();
            // **The ALLOWLIST is consulted FIRST** — a property Stylo cannot parse cannot also be one
            // the `layout.unimplemented` pref made parseable, so membership in both lists is a
            // contradiction rather than a precedence question. Checking this side first makes that
            // contradiction impossible to express instead of silently resolving it.
            if RECOVERED_LONGHANDS
                .iter()
                .any(|p| name.eq_ignore_ascii_case(p))
            {
                let value = d.0.splitn(2, ':').nth(1).unwrap_or("");
                let verdict = if recovered_value_valid(name, value) {
                    ALWAYS_SUPPORTED
                } else {
                    NEVER_SUPPORTED
                };
                return (SC::Declaration(Declaration(verdict.to_string())), true);
            }
            // Both lists answer the same question — *do we RENDER this?* — and differ only in why the
            // property became parseable. Kept separate so each carries its own evidence and can be
            // shortened independently as capabilities land.
            if PARSE_ONLY_LONGHANDS
                .iter()
                .chain(UNRENDERED_LONGHANDS.iter())
                .any(|p| name.eq_ignore_ascii_case(p))
            {
                (
                    SC::Declaration(Declaration(NEVER_SUPPORTED.to_string())),
                    true,
                )
            } else {
                (cond.clone(), false)
            }
        }
        SC::Not(inner) => {
            let (i, c) = rewrite_parse_only(inner, depth + 1);
            (SC::Not(Box::new(i)), c)
        }
        SC::Parenthesized(inner) => {
            let (i, c) = rewrite_parse_only(inner, depth + 1);
            (SC::Parenthesized(Box::new(i)), c)
        }
        SC::And(list) => {
            let mut changed = false;
            let out = list
                .iter()
                .map(|c| {
                    let (i, ch) = rewrite_parse_only(c, depth + 1);
                    changed |= ch;
                    i
                })
                .collect();
            (SC::And(out), changed)
        }
        SC::Or(list) => {
            let mut changed = false;
            let out = list
                .iter()
                .map(|c| {
                    let (i, ch) = rewrite_parse_only(c, depth + 1);
                    changed |= ch;
                    i
                })
                .collect();
            (SC::Or(out), changed)
        }
        // `selector()`, `font-format()`, `font-tech()` and future syntax name no property, so the
        // pref cannot have inflated their answer.
        other => (other.clone(), false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// W7.S5.t.css_parse.20261211.a.a: the deepest substitution and the longest `var()` chain the
    /// bound lets through. A release build cascades them in 4 MiB, half the shell's main stack; debug
    /// frames are about four times the size and need about 12 MiB.
    #[test]
    fn the_largest_substitutions_allowed_fit_half_the_main_stack() {
        std::thread::Builder::new()
            .stack_size(if cfg!(debug_assertions) { 16 } else { 4 } << 20)
            .spawn(largest_allowed_substitutions)
            .expect("spawn")
            .join()
            .expect("cascade");
    }

    fn largest_allowed_substitutions() {
        let (open, close) = ("calc(".repeat(126), ")".repeat(126));
        let mut css = String::from(":root{--a0:40px;--b0:30px");
        for i in 1..=4 {
            css += &format!(";--a{i}:{open}var(--a{}){close}", i - 1);
        }
        let last = crate::var_depth::MAX_VAR_CHAIN - 1;
        for i in 1..=last {
            css += &format!(";--b{i}:var(--b{})", i - 1);
        }
        css += &format!("}}#a{{width:{open}var(--a4){close}}}#b{{width:var(--b{last})}}");
        let dom = manuk_html::parse(&format!("<style>{css}</style><p id=a></p><p id=b></p>"));
        let styles = cascade_via_stylo(&dom, &[Stylesheet::parse(&css)], 800.0, 600.0);
        let widths: Vec<_> = dom
            .flat_descendants(dom.root())
            .into_iter()
            .filter(|&n| dom.tag_name(n) == Some("p"))
            .map(|n| styles[&n].width)
            .collect();
        assert_eq!(widths, [crate::Dim::Px(40.0), crate::Dim::Px(30.0)]);
    }

    /// ⚠⚠⚠ **THE TWO UA SHEETS ARE HAND-MAINTAINED TWINS AND THEY DRIFT — SO MAKE THE DRIFT A
    /// GATE INSTEAD OF A COMMENT.**
    ///
    /// `UA_CSS` (Stylo, the SHIPPING cascade) and `apply_ua_defaults` (`MinimalCascade`, which is
    /// what `manuk-agent` and every non-`stylo` build run) must agree about which elements are
    /// **block**. They have now disagreed three ticks running, in both directions:
    ///
    /// * **t851** — `MinimalCascade` gave `box-sizing: border-box` to all four form tags and
    ///   `stylo_engine.rs` gave it to none. Each sheet's error hid the other's from whichever test
    ///   you happened to write.
    /// * **t853** — `UA_CSS` blocks `form, fieldset, center, menu, dl` and `summary`; this list
    ///   carried the table family and **none of the rest**, so under `MinimalCascade` a `<form>`
    ///   was a *boxless inline*. Once an inline reported its own content area, the form's box came
    ///   out **smaller than the button inside it**, and `A11yNode::hit_test` — smallest-area-wins —
    ///   gave the agent's coordinate click to the form instead of the control.
    ///
    /// The comment above `apply_ua_defaults` has said *"keep in lockstep"* the whole time. A
    /// comment cannot go red. This reads the shipping sheet's own `display: block` rule as the
    /// source of truth and asserts the minimal cascade agrees, tag by tag.
    ///
    /// **How it goes RED:** delete any tag from either list. Removing `form` from
    /// `apply_ua_defaults` reproduces the t853 mis-actuation exactly.
    /// **The `display: none` half of the same lockstep — the half that was not covered, and where
    /// the next drift happened.**
    ///
    /// ⭐⭐⭐ `both_ua_sheets_agree_on_which_elements_are_block` existed, its doc comment even says
    /// *"(MinimalCascade — what manuk-agent runs)"*, and it reads `UA_CSS`'s **`display: block`**
    /// rule only. `option, optgroup { display: none }` sat one screen above it for the whole time,
    /// diverging from a `MinimalCascade` that never listed them — so a `<select>` exposed **no
    /// options at all** under one cascade and every option under the other, and which you got
    /// depended on a cargo feature. A gate named for a plural asserts a sample and reads as a
    /// population.
    ///
    /// ⚠ And the drift recurred immediately in the other direction: t1463 corrected the Stylo sheet
    /// to Chrome's `block` and left `apply_ua_defaults` at its `inline` fallback. Fixing one sheet
    /// is exactly the failure the lockstep comment describes, and it happened one tick after the
    /// comment was quoted in a journal entry. **A rule that is only prose gets obeyed only when
    /// someone remembers it.**
    ///
    /// **How it goes RED:** put `option, optgroup` back in either sheet's `display: none` list, or
    /// remove them from `apply_ua_defaults`.
    #[test]
    fn both_ua_sheets_agree_on_which_elements_are_display_none() {
        // Every plain-tag selector list in UA_CSS whose declaration is exactly `display: none`.
        // Attribute and descendant selectors (`[hidden]`, `details > *`) are conditional and are
        // not per-tag defaults, so they are not comparable to `apply_ua_defaults` and are skipped
        // by the `is_ascii_alphanumeric` filter below.
        let mut hidden: Vec<&str> = Vec::new();
        for chunk in UA_CSS
            .split("{ display: none; }")
            .take(UA_CSS.matches("{ display: none; }").count())
        {
            let sel = &chunk[chunk
                .rfind("*/")
                .map(|i| i + 2)
                .unwrap_or(0)
                .max(chunk.rfind('}').map(|i| i + 1).unwrap_or(0))
                .max(chunk.rfind(';').map(|i| i + 1).unwrap_or(0))..];
            for t in sel.split(',') {
                let t = t.trim();
                if !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric()) {
                    hidden.push(t);
                }
            }
        }
        assert!(
            hidden.contains(&"param") && hidden.contains(&"datalist") && hidden.len() >= 5,
            "the UA_CSS `display: none` rules did not parse — got {hidden:?}. This assertion \
             exists so a reformatting of the sheet cannot silently turn this gate into a no-op \
             over an empty list, which is the vacuous-gate failure mode."
        );

        let ua_display = |tag: &str| {
            let mut s = crate::ComputedStyle::initial();
            let el = manuk_dom::ElementData {
                name: tag.to_string(),
                attrs: Vec::new(),
                namespace: None,
            };
            crate::apply_ua_defaults(&mut s, &el);
            s.display
        };

        let mut drifted = Vec::new();
        for tag in &hidden {
            if ua_display(tag) != crate::Display::None {
                drifted.push(format!("{tag}: UA_CSS none, minimal {:?}", ua_display(tag)));
            }
        }

        // ⚠ THE OTHER DIRECTION, which is the one t1463 broke. An element the shipping sheet gives
        //   a real display to must not be `None` here — nor left at the `inline` fallback when the
        //   sheet says `block`, because that is the same divergence wearing a milder value.
        for (tag, want) in [
            ("option", crate::Display::Block),
            ("optgroup", crate::Display::Block),
        ] {
            let got = ua_display(tag);
            if got != want {
                drifted.push(format!(
                    "{tag}: UA_CSS says `display: block` (Chrome agrees), minimal says {got:?}"
                ));
            }
        }

        assert!(
            drifted.is_empty(),
            "THE TWO UA SHEETS HAVE DRIFTED ON `display`. `stylo_engine.rs`'s UA_CSS and \
             `apply_ua_defaults` (MinimalCascade — what manuk-agent runs) disagree: {drifted:?}.\n  \
             An element hidden in one cascade and not the other is absent from the accessibility \
             tree in one build and present in the other — which is how every `<select>` on the web \
             lost its options for an agent while WPT, which runs the other configuration, saw \
             nothing wrong."
        );
    }

    #[test]
    fn both_ua_sheets_agree_on_which_elements_are_block() {
        // The shipping sheet's block rule, read out of the sheet rather than re-typed — a copy
        // would drift for the same reason the two sheets did.
        let decl = "{ display: block; }";
        let rule = UA_CSS
            .split(decl)
            .next()
            .expect("UA_CSS has a `display: block` rule");
        let selectors = &rule[rule
            .rfind("*/")
            .map(|i| i + 2)
            .unwrap_or(0)
            .max(rule.rfind('}').map(|i| i + 1).unwrap_or(0))..];
        let tags: Vec<&str> = selectors
            .split(',')
            .map(|t| t.trim())
            .filter(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric()))
            .collect();
        assert!(
            tags.len() > 20 && tags.contains(&"form") && tags.contains(&"div"),
            "the UA_CSS block rule did not parse — got {tags:?}. This assertion exists so a \
             reformatting of the sheet cannot silently turn this gate into a no-op over an empty \
             list, which is the vacuous-gate failure mode."
        );

        let mut drifted = Vec::new();
        for tag in &tags {
            let mut s = crate::ComputedStyle::initial();
            let el = manuk_dom::ElementData {
                name: (*tag).to_string(),
                attrs: Vec::new(),
                namespace: None,
            };
            crate::apply_ua_defaults(&mut s, &el);
            // `table` and `caption` are block-level in CSS's sense and carry their own more
            // specific inner display in the minimal cascade; everything else must be plain Block.
            let ok = matches!(
                s.display,
                crate::Display::Block | crate::Display::Table | crate::Display::TableCaption
            );
            if !ok {
                drifted.push(format!("{tag} -> {:?}", s.display));
            }
        }
        assert!(
            drifted.is_empty(),
            "THE TWO UA SHEETS HAVE DRIFTED. `stylo_engine.rs`'s UA_CSS says these are \
             `display: block`; `apply_ua_defaults` (MinimalCascade — what manuk-agent runs) does \
             not: {drifted:?}.\n  A block element laid out as a boxless inline gets its geometry \
             lifted from its children, which is how a <form> ended up SMALLER than the <button> \
             inside it and stole the agent's click (t853)."
        );
    }

    /// `supports_condition` is the ONE evaluator behind both `@supports` and `CSS.supports()`.
    /// These assert it at the Rust boundary, so a JS-side regression and an engine-side one fail
    /// in different places.
    #[test]
    fn supports_condition_answers_from_the_real_parser() {
        // Implemented.
        assert!(supports_condition("display: flex"));
        assert!(supports_condition("(display: flex)"));
        assert!(supports_condition("position: sticky"));
        assert!(supports_condition("color: red"));
        // Container queries LANDED (tick 379: sized cascade re-pass + the @container supplement),
        // so the honest answer FLIPPED — the old `assert!(!...)` here was the honest "no" of an
        // engine without them, and keeping it now would be the inverse lie. This is the documented
        // moment from the honest-answer rule: the gate follows the capability, never the reverse.
        assert!(supports_condition("container-type: inline-size"));
        // ── Real properties this engine does not implement — the ones whose false "yes" made pages
        //    discard a working fallback. All of these PARSE (the cascade flips `layout.unimplemented`
        //    for the four properties in that set it really renders), so Stylo alone answers yes and
        //    `PARSE_ONLY_LONGHANDS` is what makes the answer honest.
        assert!(!supports_condition("view-transition-name: foo"));
        assert!(!supports_condition("offset-path: none"));
        assert!(!supports_condition("mask-repeat: no-repeat"));
        // ── The SECOND category (t591): properties Stylo's servo build parses NATIVELY, behind no
        //    pref at all, that this engine still does not render. t576 scoped its fix to the
        //    `layout.unimplemented` set and was one category too narrow — `filter` is on 51.9% of page
        //    loads and answered YES, which is the costliest possible wrong answer here because there
        //    is no cascade-level workaround for a blur.
        //
        //    **`filter` LEFT THIS SET AT TICK 592** — it is rendered now, so the honest answer
        //    flipped a second time and its assertion moved down to the rendered group. Two flips in
        //    two ticks is not churn: t591 corrected a lie, t592 removed the reason for it.
        // `clip-path` moved to the rendered set at t593 (basic shapes).
        // `mix-blend-mode` moved to the rendered set at t594.
        assert!(!supports_condition("isolation: isolate"));
        assert!(!supports_condition("text-justify: inter-word"));
        // `writing-mode` LANDED at tick 1343 (the subtree transposes and the glyphs turn), so the
        // honest answer flipped exactly as `container-type` and `filter` did before it — the gate
        // follows the capability, never the reverse. Its unimplemented HALF keeps its `no` on the
        // line below, which is what stops this flip from over-claiming.
        assert!(supports_condition("writing-mode: vertical-rl"));
        assert!(!supports_condition("text-orientation: upright"));
        // …and composition still resolves through Stylo for the remaining list too.
        assert!(supports_condition("not (isolation: isolate)"));
        assert!(!supports_condition(
            "(display: flex) and (isolation: isolate)"
        ));
        assert!(supports_condition(
            "(display: flex) or (isolation: isolate)"
        ));
        // ── …and the properties that ARE rendered must keep answering yes, or the fix has traded a
        //    false yes for a worse false no. Three of them arrive through the MinimalCascade
        //    recovery block rather than a `clone_*` accessor.
        assert!(supports_condition("filter: blur(4px)"));
        assert!(supports_condition("clip-path: circle(50%)"));
        assert!(supports_condition("mix-blend-mode: multiply"));
        assert!(supports_condition("backdrop-filter: blur(4px)"));
        // `zoom` is RENDERED — by Stylo's own effective-zoom machinery, not by a field we read —
        // so the honest answer is yes. It was a FALSE NO until tick 601 measured it.
        assert!(supports_condition("zoom: 2"));
        assert!(supports_condition(
            "(display: flex) and (filter: blur(4px))"
        ));
        assert!(!supports_condition("not (filter: blur(4px))"));
        assert!(supports_condition("user-select: none"));
        assert!(supports_condition("color-scheme: dark"));
        assert!(supports_condition("mask-image: url(a.svg)"));
        assert!(supports_condition("text-overflow: ellipsis"));
        // ── COMPOSITION, which is the whole difficulty. `not (<unsupported>)` is TRUE — the case a
        //    filter that merely asked "does the text mention a banned property?" gets backwards. The
        //    condition tree is rewritten and handed back to Stylo precisely so this comes out right.
        assert!(supports_condition("not (offset-path: none)"));
        assert!(!supports_condition(
            "(display: flex) and (offset-path: none)"
        ));
        assert!(supports_condition("(display: flex) or (offset-path: none)"));
        assert!(supports_condition(
            "(user-select: none) and (display: flex)"
        ));
        // Nonsense.
        assert!(!supports_condition("notaproperty: 1"));
        assert!(!supports_condition("color: notacolor"));
        assert!(!supports_condition("color"));
        assert!(!supports_condition(""));
        // Compound conditions come free from Stylo — a lookup table would need its own parser.
        assert!(supports_condition("(display: flex) and (color: red)"));
        assert!(!supports_condition("(display: flex) and (notaprop: 1)"));
        assert!(supports_condition("not (notaprop: 1)"));
        assert!(!supports_condition("not (display: flex)"));
    }

    /// A condition carrying a block delimiter must not be able to close the probe stylesheet and
    /// have its own rules parsed — that would answer a question nobody asked.
    #[test]
    fn supports_condition_cannot_be_escaped_with_a_brace() {
        assert!(!supports_condition(
            "(display:flex) { } @supports (display:flex)"
        ));
        assert!(!supports_condition("}"));
    }

    /// `text-align: start` (the INITIAL value) and `end` resolve to physical left/right against the
    /// element's `direction`. The map hard-wired `end`→right and `start`→left, so an RTL paragraph —
    /// the whole Arabic/Hebrew/Persian web — left-aligned its body text instead of right-aligning.
    ///
    /// RED, run: delete the `resolve_physical` line in `cascade_via_stylo_sized` (or revert
    /// `map_text_align` to `End=>Right, _=>Left`). The `dir=rtl` default reads `Left`, not `Right`.
    #[test]
    fn text_align_start_and_end_resolve_against_direction() {
        let dom = manuk_html::parse(
            r#"<p id="l">a</p><p id="r" dir="rtl">ب</p><p id="re" dir="rtl" style="text-align:end">ب</p><p id="rl" dir="rtl" style="text-align:left">ب</p>"#,
        );
        let sheet = Stylesheet::parse("");
        let map = cascade_via_stylo(&dom, std::slice::from_ref(&sheet), 800.0, 600.0);
        let id = |v: &str| {
            dom.descendants(dom.root())
                .find(|&n| dom.element(n).and_then(|e| e.attr("id")) == Some(v))
                .unwrap()
        };
        use crate::TextAlign as A;
        // LTR default: initial `start` → left.
        assert_eq!(map[&id("l")].text_align, A::Left, "LTR start→left");
        // RTL default: initial `start` → RIGHT — the fix.
        assert_eq!(map[&id("r")].text_align, A::Right, "RTL start→right");
        // `text-align:end` in RTL → left.
        assert_eq!(map[&id("re")].text_align, A::Left, "RTL end→left");
        // An explicit PHYSICAL `left` is honoured even in RTL (not logical).
        assert_eq!(
            map[&id("rl")].text_align,
            A::Left,
            "explicit physical left stays left in RTL"
        );
    }

    /// **CSS NESTING: `&` MUST BE SUBSTITUTED WITH THE ENCLOSING SELECTOR, NOT LEFT TO MEAN `<html>`.**
    ///
    /// `RuleIndex` recurses into a style rule's nested rules (t659) but used to index their selectors
    /// verbatim — and a verbatim `&` is `Component::ParentSelector`, which the matcher resolves as
    /// `scope_element` if one is set and **`element.is_root()`** if not. We never set one, so every
    /// `&` on the web matched `<html>`.
    ///
    /// ⚠ It did not fail as a clean "nested rules are dropped", which is why it survived: the
    /// DESCENDANT form matched *by accident* (`<html>` is an ancestor of everything), so it applied
    /// document-wide while carrying no specificity from `&`. Measured against live Chromium:
    ///
    /// | rule | Chrome | was |
    /// |---|---|---|
    /// | `#a { width:50px; & { width:300px } }` | 300 | **50** |
    /// | `#h { width:40px; &:not(.x){ width:260px } }` | 260 | **40** |
    /// | `.p { & > span { width:240px } }` | 240 | **73** |
    /// | `#other { & .leak { width:500px } }` (a `.leak` INSIDE `#other`) | 500 | **100** |
    ///
    /// This asserts all four shapes plus the two that already worked, and — the load-bearing one —
    /// that a nested descendant rule does **NOT** leak to a `.leak` outside `#other`, which is the
    /// over-match the root accident produced and which a fix that merely "makes `&` match anything"
    /// would leave in place.
    ///
    /// RED, run: replace `sr.selectors.replace_parent_selector(p)` with `sr.selectors.clone()` in
    /// `RuleIndex::add_rules` — `bare`, `compound` and `child` read their un-nested widths (50/40/30)
    /// and `inside` reads 100 instead of 500.
    #[test]
    fn a_nested_rules_ampersand_resolves_to_the_enclosing_selector_not_the_root() {
        let dom = manuk_html::parse(
            r#"<div id="a">x</div>
               <div id="h">x</div>
               <div class="p"><span id="c3">x</span></div>
               <div id="other"><div class="leak" id="inside">x</div></div>
               <div><div class="leak" id="outside">x</div></div>"#,
        );
        let sheet = Stylesheet::parse(
            "#a { width: 50px; & { width: 300px } }
             #h { width: 40px; &:not(.x) { width: 260px } }
             .p { & > span { width: 240px; display: block } }
             #other { & .leak { width: 500px } }
             .leak { width: 100px }",
        );
        let map = cascade_via_stylo(&dom, std::slice::from_ref(&sheet), 1200.0, 800.0);
        let id = |v: &str| {
            dom.descendants(dom.root())
                .find(|&n| dom.element(n).and_then(|e| e.attr("id")) == Some(v))
                .unwrap()
        };
        let w = |v: &str| map[&id(v)].width;
        use crate::Dim;
        assert_eq!(
            w("a"),
            Dim::Px(300.0),
            "a bare `&` must select the parent rule's subject"
        );
        assert_eq!(
            w("h"),
            Dim::Px(260.0),
            "`&:not(.x)` is a compound on the parent's subject, not a selector for the root"
        );
        assert_eq!(
            w("c3"),
            Dim::Px(240.0),
            "`& > span` must resolve `&` to `.p`, so the child combinator has a real left-hand side"
        );
        // The two halves of the descendant case. `inside` proves the rule APPLIES (and, because
        // `.leak{width:100px}` follows it in source order, that `&` contributed `#other`'s
        // specificity — an unresolved `&` loses this tie and reads 100).
        assert_eq!(
            w("inside"),
            Dim::Px(500.0),
            "`& .leak` must match inside #other AND carry #other's specificity"
        );
        // …and `outside` proves it does NOT leak, which the `<html>`-matching accident did.
        assert_eq!(
            w("outside"),
            Dim::Px(100.0),
            "`& .leak` must NOT match a .leak outside #other — the root accident made every nested \
             descendant rule document-wide"
        );
    }

    /// **An author `padding: 0` on a table cell survives the presentational hints.** The UA default
    /// (1px) belongs to the UA-origin sheet, where a reset outranks it; it must NOT be re-applied
    /// afterwards on a `padding == 0` test, because 0 is `padding`'s *initial value* — so that test
    /// cannot distinguish "the author reset it" from "nobody set it", and it answered the wrong one.
    /// Every `* { padding: 0 }` reset (Tailwind preflight, Normalize, every hand-rolled reset) got
    /// its table cells silently re-padded: 2px too wide, 2px too tall, and every row below shifted.
    ///
    /// Both halves are asserted, because the fix is only correct if the DEFAULT still arrives:
    /// a bare `<td>` keeps 1px, and a reset `<td>` gets 0. Chromium, live, on the same markup:
    /// reset cell `43×20`, default cell `45×22`.
    ///
    /// RED, run: restore `if matches!(tag, "td"|"th") && s.padding == Sides::all(Dim::Px(0.0)) {
    /// s.padding = Sides::all(Dim::Px(1.0)) }` in `apply_presentational_hints` — the three reset
    /// assertions read `Px(1.0)`. Delete `td, th { padding: 1px }` from `UA_CSS` and the default
    /// assertion reads `Px(0.0)` instead.
    #[test]
    fn an_author_padding_reset_on_a_table_cell_is_not_undone_by_the_ua_default() {
        let dom = manuk_html::parse(
            r#"<table><tr>
                 <td id="bare">d</td>
                 <td id="reset">r</td>
                 <td id="inline" style="padding:0">i</td>
                 <th id="star">s</th>
               </tr></table>"#,
        );
        // Three shapes of the same author intent: the weak-selector reset that a UA-origin sheet
        // must lose to, an id rule, and an inline style.
        let sheet = Stylesheet::parse("#reset { padding: 0 } * { padding: 0 } th { padding: 0 }");
        let map = cascade_via_stylo(&dom, std::slice::from_ref(&sheet), 800.0, 600.0);
        let id = |v: &str| {
            dom.descendants(dom.root())
                .find(|&n| dom.element(n).and_then(|e| e.attr("id")) == Some(v))
                .unwrap()
        };
        use crate::Dim;
        for who in ["reset", "inline", "star"] {
            assert_eq!(
                map[&id(who)].padding,
                crate::Sides::all(Dim::Px(0.0)),
                "author `padding:0` must reach the cell ({who})"
            );
        }
        // …and the UA default must still be delivered, by the sheet, to a cell nobody styled.
        // (`* { padding: 0 }` above is specificity 0,0,0 in the AUTHOR origin, so it still wins
        // over the UA sheet here — that is why `bare` is asserted from a second cascade.)
        let plain = Stylesheet::parse("");
        let map2 = cascade_via_stylo(&dom, std::slice::from_ref(&plain), 800.0, 600.0);
        assert_eq!(
            map2[&id("bare")].padding,
            crate::Sides::all(Dim::Px(1.0)),
            "an unstyled cell still gets the UA 1px from UA_CSS"
        );
    }

    /// `text-indent` reaches the SHIPPING cascade: Stylo computes it and `stylo_map` consumes the
    /// `.length` into `text_indent`. Without the map arm the field stays 0, so first-line
    /// indentation and the image-replacement idiom (`text-indent:-9999px`) both silently no-op.
    ///
    /// RED, run: delete the `s.text_indent = lp_to_dim(...)` line in `stylo_map.rs`. Both the 40px
    /// and the −9999px assertions read `Dim::Px(0.0)`.
    #[test]
    fn text_indent_maps_through_the_stylo_cascade() {
        let dom = manuk_html::parse(
            r#"<p id="a" style="text-indent:40px">x</p><p id="b" style="text-indent:-9999px">x</p>"#,
        );
        let sheet = Stylesheet::parse("");
        let map = cascade_via_stylo(&dom, std::slice::from_ref(&sheet), 800.0, 600.0);
        let id = |v: &str| {
            dom.descendants(dom.root())
                .find(|&n| dom.element(n).and_then(|e| e.attr("id")) == Some(v))
                .unwrap()
        };
        use crate::Dim;
        assert_eq!(map[&id("a")].text_indent, Dim::Px(40.0), "40px indent maps");
        assert_eq!(
            map[&id("b")].text_indent,
            Dim::Px(-9999.0),
            "the image-replacement −9999px indent maps"
        );
    }

    /// `-webkit-line-clamp` reaches the SHIPPING cascade via the MinimalCascade recovery merge —
    /// stylo 0.19 gates the property to `engine="gecko"`, so the servo build never parses it and the
    /// field would stay `None` (every line of a clamped card/excerpt shown) without the recovery line.
    ///
    /// RED, run: delete `cs.line_clamp = m.line_clamp;` in the merge loop. The assertion reads `None`.
    #[test]
    fn line_clamp_recovers_through_the_stylo_cascade() {
        let dom = manuk_html::parse(
            r#"<div id="a" style="-webkit-line-clamp:3;overflow:hidden">x</div><div id="b">y</div>"#,
        );
        let sheet = Stylesheet::parse("");
        let map = cascade_via_stylo(&dom, std::slice::from_ref(&sheet), 800.0, 600.0);
        let id = |v: &str| {
            dom.descendants(dom.root())
                .find(|&n| dom.element(n).and_then(|e| e.attr("id")) == Some(v))
                .unwrap()
        };
        assert_eq!(map[&id("a")].line_clamp, Some(3), "line-clamp:3 recovers");
        assert_eq!(
            map[&id("b")].line_clamp,
            None,
            "unset stays None (not inherited)"
        );
    }

    /// **`display: -webkit-box` reaches the SHIPPING cascade** — and it is the half that switches on
    /// the `-webkit-line-clamp` recovery directly above it. Both keywords are
    /// `#[cfg(feature = "gecko")]` in stylo 0.19's display parser, so the servo build rejects the
    /// declaration outright and a clamped `<span>` stays `inline`; the clamp only ever fires on a
    /// block, so the card-excerpt idiom showed every one of its lines.
    ///
    /// Measured vs live Chromium (200px card, `font:16px/20px sans-serif`, the SPAN's box):
    ///
    /// | markup | Chrome | was |
    /// |---|---|---|
    /// | `-webkit-box` + `-webkit-line-clamp:2` | `200×40` (computes `flow-root`) | `195×57` ❌ |
    /// | `-webkit-box` alone | `200×60` (computes `-webkit-box`) | `182×57` ❌ |
    /// | `-webkit-inline-box` | `108×20`, shrink-to-fit | `108×17` ❌ |
    ///
    /// All three are Chrome-exact after the fix. On `momon-ga.com` (48 hits of
    /// `display: -webkit-box → inline` in the mechanism oracle) shape went 0.509 → 0.565.
    ///
    /// RED, run: delete the `m.legacy_webkit_box` recovery in the merge loop — `a` reads `Inline`.
    ///
    /// ⚠ The last assertion is the load-bearing one: the recovery must copy the MARKER, not the
    /// MinimalCascade's `display`, or the shipping path silently adopts the weaker cascade's opinion
    /// on every element that has one (the two-cascades trap). A later `display` declaration that wins
    /// the cascade clears the marker and must survive.
    #[test]
    fn webkit_box_display_recovers_through_the_stylo_cascade() {
        let dom = manuk_html::parse(
            r#"<span id="a" style="display:-webkit-box">x</span>
               <span id="b" style="display:-webkit-inline-box">y</span>
               <span id="c" style="display:-webkit-box;display:flex">z</span>
               <span id="d">w</span>"#,
        );
        let sheet = Stylesheet::parse("");
        let map = cascade_via_stylo(&dom, std::slice::from_ref(&sheet), 800.0, 600.0);
        let id = |v: &str| {
            dom.descendants(dom.root())
                .find(|&n| dom.element(n).and_then(|e| e.attr("id")) == Some(v))
                .unwrap()
        };
        assert_eq!(
            map[&id("a")].display,
            crate::Display::Block,
            "-webkit-box is BLOCK-level — the clamp only runs on a block"
        );
        assert_eq!(
            map[&id("b")].display,
            crate::Display::InlineBlock,
            "-webkit-inline-box is inline-level and shrink-to-fit"
        );
        assert_eq!(
            map[&id("c")].display,
            crate::Display::Flex,
            "a later display declaration WINS — the recovery must not resurrect the legacy value"
        );
        assert_eq!(
            map[&id("d")].display,
            crate::Display::Inline,
            "an untouched span is unaffected (the recovery is not a blanket display copy)"
        );
    }

    /// `content: attr(name)` in a `::before`/`::after` resolves to the element's live attribute
    /// value — the whole of CSS tooltips (`[data-tip]::after`), print link URLs (`a::after{
    /// content:" ("attr(href)")"}`), breadcrumb separators and generated data labels. Before this
    /// the extraction loop kept only `String` items and dropped `Attr`, so every such pseudo drew
    /// an EMPTY box — present in the tree, invisible on the page.
    ///
    /// RED, run: revert the `ContentItem::Attr` arm. `after` reads `" ()"` (parentheses, no href)
    /// and `before` reads `""` — both assertions fail, which is exactly the silent blank the fix
    /// removes. A missing attribute yields the empty string, never a dropped pseudo (CSS2.1).
    #[test]
    fn content_attr_resolves_the_elements_attribute() {
        let dom = manuk_html::parse(r#"<a href="/x" data-tip="hi">link</a>"#);
        let sheet = Stylesheet::parse(
            r#"a::after{content:" ("attr(href)")"} a::before{content:attr(data-tip)}"#,
        );
        let map = cascade_via_stylo(&dom, std::slice::from_ref(&sheet), 800.0, 600.0);
        let a = dom
            .descendants(dom.root())
            .find(|&n| dom.tag_name(n) == Some("a"))
            .unwrap();
        let s = &map[&a];
        assert_eq!(
            s.after.as_ref().and_then(|p| p.content_text()),
            Some(" (/x)".to_string()),
            "content:attr(href) with surrounding strings must resolve the href"
        );
        assert_eq!(
            s.before.as_ref().and_then(|p| p.content_text()),
            Some("hi".to_string()),
            "content:attr(data-tip) must resolve the data attribute"
        );
    }
    use crate::Rgba;

    /// End-to-end: Stylo parses + matches + cascades a real author sheet over the arena
    /// DOM, and the ComputedValues map back onto our style — including inheritance and
    /// the `var()` custom-property resolution the minimal engine can't do.
    #[test]
    fn stylo_cascade_matches_and_inherits() {
        // <body><p class="lead">hi<em>x</em></p></body>
        let mut dom = Dom::new();
        let body = dom.create_element("body");
        let p = dom.create_element("p");
        dom.set_attr(p, "class", "lead");
        let em = dom.create_element("em");
        dom.set_attr(em, "style", "color: rgb(0, 128, 0)");
        dom.append_child(dom.root(), body);
        dom.append_child(body, p);
        dom.append_child(p, em);

        // A class selector sets color via a custom property; children inherit it.
        let sheet = Stylesheet::parse(
            ":root { --brand: rgb(10, 20, 30); }              .lead { color: var(--brand); font-weight: 700; width: 200px; margin-top: 10px;                      display: block; padding: 4px; }",
        );
        let map = cascade_via_stylo(&dom, std::slice::from_ref(&sheet), 800.0, 600.0);

        let ps = &map[&p];
        assert_eq!(
            ps.color,
            Rgba::new(10, 20, 30, 255),
            "var() resolved on .lead"
        );
        assert_eq!(ps.font_weight, 700, "author weight applied");
        assert_eq!(
            ps.width,
            crate::Dim::Px(200.0),
            "width mapped through the cascade"
        );
        assert_eq!(ps.margin.top, crate::Dim::Px(10.0), "margin-top mapped");
        assert_eq!(
            ps.padding.left,
            crate::Dim::Px(4.0),
            "padding shorthand mapped"
        );
        assert_eq!(ps.display, crate::Display::Block, "display mapped");
        // UA defaults flow through Stylo: <body> is block even with no author rule; the
        // inline <em> stays inline (CSS initial).
        assert_eq!(
            map[&body].display,
            crate::Display::Block,
            "UA default: body is block"
        );
        assert_eq!(map[&em].display, crate::Display::Inline, "em stays inline");
        // Both color and font-weight are inherited CSS properties, so <em> gets them
        // from .lead even though no rule targets <em> directly.
        let ems = &map[&em];
        // Inline style on <em> overrides the inherited color; weight still inherits.
        assert_eq!(
            ems.color,
            Rgba::new(0, 128, 0, 255),
            "inline style= overrides inherited color"
        );
        assert_eq!(ems.font_weight, 700, "font-weight inherited by <em>");
    }

    /// W3 regression. `@supports` is how the modern web does progressive enhancement: hide a
    /// legacy fallback, then reveal the real layout inside `@supports (display:grid)`. Skipping the
    /// block meant we silently rendered the FALLBACK of every such site — Wikipedia hides its whole
    /// TOC sidebar with `display:none` and re-shows it inside `@supports (display:grid)`, so the
    /// sidebar simply never appeared.
    #[test]
    fn supports_block_rules_apply_when_the_feature_is_supported() {
        let mut dom = Dom::new();
        let body = dom.create_element("body");
        let side = dom.create_element("div");
        dom.set_attr(side, "class", "sidebar");
        dom.append_child(dom.root(), body);
        dom.append_child(body, side);

        // The exact pattern Wikipedia uses.
        let sheet = Stylesheet::parse(
            ".sidebar { display: none; }              @supports (display: grid) { .sidebar { display: block; width: 200px; } }",
        );
        let map = cascade_via_stylo(&dom, std::slice::from_ref(&sheet), 1200.0, 800.0);
        assert_eq!(
            map[&side].display,
            crate::Display::Block,
            "the @supports block must apply — grid IS supported, so the sidebar is shown, not hidden"
        );
        assert_eq!(map[&side].width, crate::Dim::Px(200.0));
    }

    /// ⚠⚠⚠ **THE SECOND ENTRANCE — `column-count` REACHING THE *SHIPPING* CASCADE.**
    ///
    /// `MinimalCascade` parses these properties by hand and its own gate covers that door. This is
    /// the other one, and it is the door every real page comes through. Both multicol longhands are
    /// `servo_pref = "layout.columns.enabled"` in Stylo's `longhands.toml`, default FALSE — so
    /// without the pref flip in `cascade_via_stylo` the declaration is refused **at parse time**
    /// and the computed value is the initial `auto`, indistinguishable from a page that never asked
    /// for columns. A layout that implements multicol perfectly against a cascade that drops the
    /// declaration renders exactly nothing new, which is the t1353/t1355 shape: a mechanism wired
    /// to one of two entrances, certified done by the gate that only knows the other one.
    ///
    /// The `columns` shorthand is asserted beside the longhands *because it has no pref of its
    /// own*: it parses either way and then expands into two longhands that were being refused, so
    /// it is the spelling most likely to look supported while doing nothing.
    #[test]
    fn multicol_longhands_survive_the_stylo_cascade() {
        let mut dom = Dom::new();
        let body = dom.create_element("body");
        dom.append_child(dom.root(), body);
        let mk = |dom: &mut Dom, cls: &str| {
            let d = dom.create_element("div");
            dom.set_attr(d, "class", cls);
            dom.append_child(body, d);
            d
        };
        let a = mk(&mut dom, "a");
        let b = mk(&mut dom, "b");
        let c = mk(&mut dom, "c");
        let d = mk(&mut dom, "d");

        let sheet = Stylesheet::parse(
            ".a { column-count: 3 } \
             .b { column-width: 180px } \
             .c { columns: 100px 4; column-gap: 40px } \
             .d { width: 100px }",
        );
        let m = cascade_via_stylo(&dom, std::slice::from_ref(&sheet), 1200.0, 800.0);

        assert_eq!(
            m[&a].column_count,
            Some(3),
            "`column-count: 3` must survive the SHIPPING cascade — if this is None the pref is off \
             and every multicol page on the web renders as one column"
        );
        assert_eq!(m[&a].column_width, None, "`column-width` stays auto here");
        assert_eq!(m[&b].column_width, Some(180.0));
        assert_eq!(m[&b].column_count, None);
        // The shorthand sets BOTH halves, and the authored gap must beat the 1em default.
        assert_eq!(m[&c].column_count, Some(4));
        assert_eq!(m[&c].column_width, Some(100.0));
        assert_eq!(m[&c].column_gap, crate::Dim::Px(40.0));
        assert!(
            !m[&c].column_gap_normal,
            "an authored `column-gap` clears the `normal` flag, or multicol would use 1em anyway"
        );
        // CONTROL: a box that never mentions columns is untouched, and its gap is still `normal` —
        // which is 0 for the flex/grid reading of the same property and 1em for the multicol one.
        assert_eq!(m[&d].column_count, None);
        assert_eq!(m[&d].column_width, None);
        assert!(
            m[&d].column_gap_normal,
            "`column-gap`'s initial value is the KEYWORD `normal`, and the keyword is what the two \
             readings of this property disagree about — resolving it in the cascade loses the \
             disagreement"
        );
    }

    /// Responsive `@media`: a media block's rules apply only when its query matches the current
    /// viewport (evaluated against the real width the render path threads in).
    #[test]
    fn media_query_applies_by_viewport_width() {
        // <body><div class="box"></div></body>
        let mut dom = Dom::new();
        let body = dom.create_element("body");
        let bx = dom.create_element("div");
        dom.set_attr(bx, "class", "box");
        dom.append_child(dom.root(), body);
        dom.append_child(body, bx);

        let sheet = Stylesheet::parse(
            ".box { display: block; width: 500px; } \
             @media (max-width: 600px) { .box { display: none; width: 100px; } } \
             @media (min-width: 1000px) { .box { width: 900px; } }",
        );

        // Narrow (400px): the max-width:600 block matches → display:none, width:100. The
        // min-width:1000 block does NOT match.
        let narrow = cascade_via_stylo(&dom, std::slice::from_ref(&sheet), 400.0, 800.0);
        assert_eq!(
            narrow[&bx].display,
            crate::Display::None,
            "@media(max-width:600) applies at 400px"
        );
        assert_eq!(narrow[&bx].width, crate::Dim::Px(100.0));

        // Mid (800px): neither media block matches → base rule only.
        let mid = cascade_via_stylo(&dom, std::slice::from_ref(&sheet), 800.0, 800.0);
        assert_eq!(
            mid[&bx].display,
            crate::Display::Block,
            "no @media matches at 800px"
        );
        assert_eq!(mid[&bx].width, crate::Dim::Px(500.0));

        // Wide (1200px): the min-width:1000 block matches → width:900 (later rule wins over base).
        let wide = cascade_via_stylo(&dom, std::slice::from_ref(&sheet), 1200.0, 800.0);
        assert_eq!(
            wide[&bx].display,
            crate::Display::Block,
            "base display at 1200px"
        );
        assert_eq!(
            wide[&bx].width,
            crate::Dim::Px(900.0),
            "@media(min-width:1000) applies at 1200px"
        );
    }

    /// `@container`: a container-gated rule applies only on the SIZED re-pass, and only when the
    /// nearest ancestor container's laid-out inline size crosses the condition. The unsized pass
    /// (every first cascade — no layout has run) must hold container rules off entirely: an
    /// engine that guessed would style feature-detecting fallback pages wrong both ways.
    #[test]
    fn container_query_applies_by_container_size() {
        // <body><div id=outer><div id=inner></div></div></body>
        let mut dom = Dom::new();
        let body = dom.create_element("body");
        let outer = dom.create_element("div");
        dom.set_attr(outer, "id", "outer");
        let inner = dom.create_element("div");
        dom.set_attr(inner, "id", "inner");
        dom.append_child(dom.root(), body);
        dom.append_child(body, outer);
        dom.append_child(outer, inner);

        let sheet = Stylesheet::parse(
            "#outer { container-type: inline-size; } \
             #inner { width: 50px; } \
             @container (min-width: 400px) { #inner { width: 300px; } }",
        );

        // Unsized pass: the @container rule is held off — base width only.
        let first = cascade_via_stylo(&dom, std::slice::from_ref(&sheet), 800.0, 600.0);
        assert_eq!(
            first[&inner].width,
            crate::Dim::Px(50.0),
            "@container held off on the unsized pass"
        );

        // Sized re-pass, container content-box 500px: min-width:400 crosses → rule applies.
        let mut sizes = std::collections::HashMap::new();
        sizes.insert(outer, (500.0, 40.0));
        let wide = cascade_via_stylo_sized(
            &dom,
            std::slice::from_ref(&sheet),
            800.0,
            600.0,
            Some(sizes),
        );
        assert_eq!(
            wide[&inner].width,
            crate::Dim::Px(300.0),
            "@container(min-width:400) applies when the container is 500px"
        );

        // Sized re-pass, container 300px: condition fails → base rule stays.
        let mut sizes = std::collections::HashMap::new();
        sizes.insert(outer, (300.0, 40.0));
        let narrow = cascade_via_stylo_sized(
            &dom,
            std::slice::from_ref(&sheet),
            800.0,
            600.0,
            Some(sizes),
        );
        assert_eq!(
            narrow[&inner].width,
            crate::Dim::Px(50.0),
            "@container(min-width:400) does not apply when the container is 300px"
        );
    }

    /// **A FORM CONTROL'S UA BOX — AND THE TWO CONSTANTS THAT WERE WRONG IN OPPOSITE DIRECTIONS
    /// AND CANCELLED** (t1043).
    ///
    /// Every number below was read off headless Chrome — the boxes with `getBoundingClientRect`,
    /// the declarations with `getComputedStyle` (the t1028 method: ask the reference to recite its
    /// own sheet rather than reason about it). The load-bearing assertions are the **border-box
    /// totals**, not the individual declarations, because that is the level at which the defect was
    /// invisible:
    ///
    /// ```text
    ///                                             Chrome    before    after
    ///   <input>                    border box     205x21    205x19    205x21
    ///   <input style=font-size:20> border box     303x29    305x27    303x29   <- the second point
    ///   <input size=1>                             53x21     53x19     53x21
    ///   <textarea>                                182x36    182x36    182x36   CONTROL
    ///   <input type=checkbox>                      13x13     15x15     13x13
    /// ```
    ///
    /// ⚠⚠⚠ **`2.925·fs + 6` (a 1px border) and `2.75·fs + 8` (Chrome's 2px) ARE THE SAME NUMBER AT
    /// `fs = 13.333` AND AT NO OTHER FONT SIZE** — which is why four measured rows, all taken at
    /// the UA font, agreed with both models for many ticks and t1038 could correctly measure the
    /// border as wrong and correctly decline to change it. **The `font-size: 20px` row is the whole
    /// point of this test**: it is the second point that tells the two models apart, and it costs
    /// one line.
    ///
    /// ⚠⚠ The same shape twice over: `<textarea>`'s missing 1px of vertical UA padding was
    /// compensated by a `+ 2.0` addend in its `rows` height formula, so every intrinsic row was
    /// exact and only an author-specified height could show it.
    ///
    /// **How it goes RED — five independent mutations, each hitting a different assertion:**
    /// · `border-width: 2px` → `1px` in the sheet: the `fs20` and `size=1` heights.
    /// · intercept `2.75` → `2.925`: the `fs20` WIDTH only (205 stays exact — that is the trap).
    /// · drop `box-sizing: border-box` from checkbox/radio: the 13x13.
    /// · drop their `margin`: the margin assertions.
    /// · restore the `+ 2.0` addend, or drop `textarea { padding: 2px }`: the textarea control
    ///   (they are a cancelling pair — mutating BOTH leaves it green, which is the state this tick
    ///   found and is why the control is asserted as a TOTAL).
    #[test]
    fn a_form_controls_ua_box_is_chromes_and_two_constants_used_to_cancel() {
        let dom = manuk_html::parse(
            r#"<input id=d><input id=s1 size=1><input id=f20 style="font-size:20px">
               <input id=cb type=checkbox><input id=rd type=radio>
               <textarea id=ta></textarea><select id=se><option>a</option></select>"#,
        );
        let sheet = Stylesheet::parse("");
        let map = cascade_via_stylo(&dom, std::slice::from_ref(&sheet), 1200.0, 900.0);
        let id = |v: &str| {
            dom.descendants(dom.root())
                .find(|&n| dom.element(n).and_then(|e| e.attr("id")) == Some(v))
                .unwrap()
        };
        let px = |d: crate::Dim| match d {
            crate::Dim::Px(v) => v,
            other => panic!("expected a used length, got {other:?}"),
        };
        // The border-box total the page and every sibling actually lay out against — the sum the
        // two wrong constants used to reach by a different route.
        //
        // ⚠ A text field's HEIGHT is `auto` here on purpose: it comes from the line box at layout
        // time, so only its `padding + border` contribution is the cascade's, and that is asserted
        // directly below. **The width total carries the border too** (`content + 4 padding + 2·bw`),
        // so the two-point width assertion below is what gates the border change, and it catches
        // all three mutations independently — see the doc comment.
        let bb = |n, horiz: bool| {
            let s: &crate::ComputedStyle = &map[&n];
            let own = px(if horiz { s.width } else { s.height });
            if s.box_sizing == crate::BoxSizing::BorderBox {
                return own;
            }
            let (p, b) = if horiz {
                (
                    px(s.padding.left) + px(s.padding.right),
                    s.border_width.left + s.border_width.right,
                )
            } else {
                (
                    px(s.padding.top) + px(s.padding.bottom),
                    s.border_width.top + s.border_width.bottom,
                )
            };
            own + p + b
        };
        // ── the size ladder's WIDTH at two font sizes. One point cannot tell the models apart.
        let dw = bb(id("d"), true);
        assert!(
            (dw - 205.0).abs() < 0.51,
            "a default <input> is 205px wide in Chrome, got {dw}. ⚠ This row alone is NOT a proof: \
             it is exactly the row the old `1px border + intercept 2.925` pair also got right."
        );
        let s1w = bb(id("s1"), true);
        assert!(
            (s1w - 53.0).abs() < 0.51,
            "<input size=1> is 53px wide in Chrome, got {s1w}"
        );
        let f20w = bb(id("f20"), true);
        assert!(
            (f20w - 303.0).abs() < 0.51,
            "⚠ THE SECOND POINT, and the load-bearing row: <input style='font-size:20px'> is 303px \
             in Chrome, got {f20w}. The old intercept gives 305 here and 205 at the UA font, which \
             is why it survived — a constant fitted at ONE point cannot tell you which model it \
             fits. Border alone mutated reads 301; intercept alone 305; both 304.5."
        );
        let inp = &map[&id("d")];
        assert_eq!(
            (inp.border_width.top, inp.border_width.left),
            (2.0, 2.0),
            "Chrome computes `border: 2px inset` on a text field (getComputedStyle)"
        );
        assert_eq!(
            (px(inp.padding.top), px(inp.padding.left)),
            (1.0, 2.0),
            "…and `padding: 1px 2px`, which is the TEXT FIELD's and not the textarea's"
        );
        // ── checkbox / radio: border-box, and the asymmetric per-type margin.
        for (which, left, bottom) in [("cb", 4.0, 3.0), ("rd", 5.0, 0.0)] {
            let n = id(which);
            let s = &map[&n];
            assert_eq!(
                s.box_sizing,
                crate::BoxSizing::BorderBox,
                "{which}: Chrome computes `box-sizing: border-box` — 13px is the OUTER box, and \
                 the 1px border we draw (Chrome paints natively and declares none) made it 15x15"
            );
            assert_eq!(
                (bb(n, true), bb(n, false)),
                (13.0, 13.0),
                "{which}: Chrome measures a checkbox/radio at 13x13"
            );
            assert_eq!(
                (
                    px(s.margin.top),
                    px(s.margin.right),
                    px(s.margin.bottom),
                    px(s.margin.left)
                ),
                (3.0, 3.0, bottom, left),
                "{which}: Chrome's UA margin — asymmetric, and DIFFERENT between the two types. \
                 It is what puts the label beside the box, and a row of controls accumulates it."
            );
        }
        // ── the CONTROL, asserted as a TOTAL because its two errors cancelled.
        let (taw, tah) = (bb(id("ta"), true), bb(id("ta"), false));
        assert!(
            (taw - 182.0).abs() < 0.51 && (tah - 36.0).abs() < 0.51,
            "a default <textarea> is 182x36 in Chrome, got {taw}x{tah} — this stayed exact through \
             the whole defect, because the missing 1px of vertical UA padding and the `+ 2.0` \
             addend in the `rows` formula cancelled. Mutating BOTH back leaves this green: that is \
             what makes it a control and not a proof."
        );
        let ta = &map[&id("ta")];
        assert_eq!(
            (px(ta.padding.top), px(ta.padding.left)),
            (2.0, 2.0),
            "Chrome answers `2px` on ALL FOUR sides for a <textarea> — the `1px 2px` above belongs \
             to <input>, and one shared rule had handed it to both"
        );
        // A control that is NOT in this tick's scope, asserted so a future edit cannot quietly
        // widen the `input` rule onto it: <select> keeps its 1px border.
        assert_eq!(
            map[&id("se")].border_width.top,
            1.0,
            "<select> keeps Chrome's 1px border — the 2px rule is the text field's alone"
        );
    }
}

/// **The candidate property names the supported-set registry asks about.**
///
/// ⚠ **A CANDIDATE list, not the answer** — the answer is whatever [`supports_condition`] says about
/// each of these, which is the engine's own oracle and the same one `@supports` and `CSS.supports()`
/// consult. A name absent from this list is simply never asked, so the registry is a **lower bound**
/// on what the engine supports, and adding a name here can only ever make it more complete.
///
/// **Its bound, stated rather than implied:** this is the common CSS surface — shorthands and
/// longhands a real sheet writes — not every property in every module. It is deliberately not
/// derived from `ComputedStyle`'s fields, because those are what the engine MODELS and the question
/// here is what it can PARSE, which is a larger and different set (`PARSE_ONLY_LONGHANDS` and its
/// documented opposite exist precisely because those two sets disagree).
const CANDIDATE_PROPERTIES: &[&str] = &[
    "accent-color",
    "align-content",
    "align-items",
    "align-self",
    "all",
    "animation",
    "animation-delay",
    "animation-direction",
    "animation-duration",
    "animation-fill-mode",
    "animation-iteration-count",
    "animation-name",
    "animation-play-state",
    "animation-timing-function",
    "appearance",
    "aspect-ratio",
    "backdrop-filter",
    "backface-visibility",
    "background",
    "background-attachment",
    "background-blend-mode",
    "background-clip",
    "background-color",
    "background-image",
    "background-origin",
    "background-position",
    "background-repeat",
    "background-size",
    "block-size",
    "border",
    "border-bottom",
    "border-bottom-color",
    "border-bottom-left-radius",
    "border-bottom-right-radius",
    "border-bottom-style",
    "border-bottom-width",
    "border-collapse",
    "border-color",
    "border-left",
    "border-left-color",
    "border-left-style",
    "border-left-width",
    "border-radius",
    "border-right",
    "border-right-color",
    "border-right-style",
    "border-right-width",
    "border-spacing",
    "border-style",
    "border-top",
    "border-top-color",
    "border-top-left-radius",
    "border-top-right-radius",
    "border-top-style",
    "border-top-width",
    "border-width",
    "bottom",
    "box-shadow",
    "box-sizing",
    "break-after",
    "break-before",
    "break-inside",
    "caption-side",
    "caret-color",
    "clear",
    "clip-path",
    "color",
    "color-scheme",
    "column-count",
    "column-gap",
    "column-rule",
    "column-rule-color",
    "column-rule-style",
    "column-rule-width",
    "column-span",
    "column-width",
    "columns",
    "contain",
    "container",
    "container-name",
    "container-type",
    "content",
    "cursor",
    "direction",
    "display",
    "empty-cells",
    "field-sizing",
    "filter",
    "flex",
    "flex-basis",
    "flex-direction",
    "flex-flow",
    "flex-grow",
    "flex-shrink",
    "flex-wrap",
    "float",
    "font",
    "font-family",
    "font-feature-settings",
    "font-kerning",
    "font-optical-sizing",
    "font-size",
    "font-size-adjust",
    "font-stretch",
    "font-style",
    "font-synthesis",
    "font-variant",
    "font-variation-settings",
    "font-weight",
    "gap",
    "grid",
    "grid-area",
    "grid-auto-columns",
    "grid-auto-flow",
    "grid-auto-rows",
    "grid-column",
    "grid-column-end",
    "grid-column-start",
    "grid-row",
    "grid-row-end",
    "grid-row-start",
    "grid-template",
    "grid-template-areas",
    "grid-template-columns",
    "grid-template-rows",
    "height",
    "hyphens",
    "image-rendering",
    "inline-size",
    "inset",
    "inset-block",
    "inset-inline",
    "isolation",
    "justify-content",
    "justify-items",
    "justify-self",
    "left",
    "letter-spacing",
    "line-break",
    "line-height",
    "list-style",
    "list-style-image",
    "list-style-position",
    "list-style-type",
    "margin",
    "margin-block",
    "margin-bottom",
    "margin-inline",
    "margin-left",
    "margin-right",
    "margin-top",
    "mask",
    "mask-image",
    "mask-size",
    "max-block-size",
    "max-height",
    "max-inline-size",
    "max-width",
    "min-block-size",
    "min-height",
    "min-inline-size",
    "min-width",
    "mix-blend-mode",
    "object-fit",
    "object-position",
    "offset",
    "offset-path",
    "opacity",
    "order",
    "orphans",
    "outline",
    "outline-color",
    "outline-offset",
    "outline-style",
    "outline-width",
    "overflow",
    "overflow-anchor",
    "overflow-wrap",
    "overflow-x",
    "overflow-y",
    "overscroll-behavior",
    "padding",
    "padding-block",
    "padding-bottom",
    "padding-inline",
    "padding-left",
    "padding-right",
    "padding-top",
    "page-break-after",
    "page-break-before",
    "page-break-inside",
    "paint-order",
    "perspective",
    "perspective-origin",
    "place-content",
    "place-items",
    "place-self",
    "pointer-events",
    "position",
    "quotes",
    "resize",
    "right",
    "rotate",
    "row-gap",
    "scale",
    "scroll-behavior",
    "scroll-margin",
    "scroll-margin-top",
    "scroll-padding",
    "scroll-padding-top",
    "scroll-snap-align",
    "scroll-snap-type",
    "scrollbar-color",
    "scrollbar-gutter",
    "scrollbar-width",
    "shape-outside",
    "tab-size",
    "table-layout",
    "text-align",
    "text-align-last",
    "text-decoration",
    "text-decoration-color",
    "text-decoration-line",
    "text-decoration-style",
    "text-decoration-thickness",
    "text-emphasis",
    "text-emphasis-color",
    "text-indent",
    "text-orientation",
    "text-overflow",
    "text-rendering",
    "text-shadow",
    "text-transform",
    "text-underline-offset",
    "text-underline-position",
    "text-wrap",
    "top",
    "touch-action",
    "transform",
    "transform-box",
    "transform-origin",
    "transform-style",
    "transition",
    "transition-delay",
    "transition-duration",
    "transition-property",
    "transition-timing-function",
    "translate",
    "unicode-bidi",
    "user-select",
    "vertical-align",
    "view-transition-name",
    "visibility",
    "white-space",
    "widows",
    "width",
    "will-change",
    "word-break",
    "word-spacing",
    "word-wrap",
    "writing-mode",
    "z-index",
    "zoom",
];

/// **The set of CSS property names this engine supports** — the enumerable registry
/// `CSSStyleDeclaration` needs and did not have.
///
/// CSSOM says a declaration exposes an IDL attribute for **every supported property**, set or not.
/// `el.style`'s proxy answered `has` with *"is this property currently SET"*, so
/// `'gridTemplateColumns' in el.style` — **the** CSS feature-detection idiom, the one Modernizr and
/// every polyfill loader is built on — was `false` for every feature this engine actually has. A
/// capability we possess reported as absent makes pages take their fallback path against a working
/// engine, which is the inverse of the usual failure and strictly worse.
///
/// Tick 1171 named the fix and its blocker: *"`supports_condition` answers one declaration at a time
/// and is not enumerable, so there is no list to hand the proxy."* The half that was missing is that
/// **one-at-a-time is fine if you have candidates to ask** — [`CANDIDATE_PROPERTIES`] is that list,
/// and asking all of them costs **21ms**, measured, paid once and lazily.
pub fn supported_property_names() -> &'static [&'static str] {
    static SET: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    SET.get_or_init(|| {
        CANDIDATE_PROPERTIES
            .iter()
            .copied()
            .filter(|p| supports_condition(&format!("{p}: initial")))
            .collect()
    })
}

/// PERF.1.2.b — the incremental restyle must give, after every kind of script mutation, exactly the
/// style map a from-scratch cascade gives. The "from scratch" arm runs on a fresh thread, because the
/// reuse cache is thread-local: an empty cache can only do the full walk.
#[cfg(test)]
mod incr_tests {
    use super::*;

    const HTML: &str = "<html><head><style>\
        .a .b { color: red } .open > p { margin-left: 7px } li + li { padding-top: 3px }\
        li:nth-child(odd) { font-weight: 700 } li:last-child { color: blue } p:empty { display: none }\
        </style></head><body>\
        <div id=m class=a><span class=b>x</span><span id=s>y</span></div>\
        <ul id=l><li>1</li><li>2</li><li>3</li></ul>\
        <div id=o><p>t</p><p></p></div></body></html>";

    fn by_id(dom: &Dom, id: &str) -> NodeId {
        dom.descendants(dom.root())
            .find(|&n| dom.element(n).and_then(|e| e.id()) == Some(id))
            .unwrap()
    }

    fn full_fresh(dom: &Dom, sheets: &[Stylesheet]) -> StyleMap {
        std::thread::scope(|s| {
            s.spawn(|| cascade_via_stylo(dom, sheets, 800.0, 600.0))
                .join()
                .unwrap()
        })
    }

    /// Returns the number of elements the incremental pass walked.
    fn check(dom: &Dom, sheets: &[Stylesheet], what: &str) -> u64 {
        let before = crate::incr::incr_stats();
        let inc = cascade_via_stylo(dom, sheets, 800.0, 600.0);
        let after = crate::incr::incr_stats();
        let full = full_fresh(dom, sheets);
        assert_eq!(inc.len(), full.len(), "{what}: node count");
        for (n, cs) in &full {
            assert!(
                inc.get(n) == Some(cs),
                "{what}: node {:?} <{}> differs from the full cascade",
                n,
                dom.tag_name(*n).unwrap_or("#text")
            );
        }
        assert_eq!(after.0, before.0 + 1, "{what}: pass was not incremental");
        after.2 - before.2
    }

    /// USABLE.1.b.b — under a translucent ancestor every style changes in the opacity fold; a second pass
    /// over an unchanged DOM must hand back last pass's folded styles (0 deep copies) and equal the full
    /// cascade; a changed ancestor opacity must still re-fold.
    #[test]
    fn opacity_fold_is_memoized_across_passes() {
        let _g = crate::incr::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut dom = manuk_html::parse(
            "<html><body><div id=t style=\"opacity:.5\"><p id=a>x</p><p>y<span>z</span></p></div><p id=o>q</p></body></html>",
        );
        let sheets = MinimalCascade::collect_style_elements(&dom);
        let _ = cascade_via_stylo(&dom, &sheets, 800.0, 600.0); // primes the cache
                                                                // a harmless change elsewhere so the next pass is incremental
        let o = by_id(&dom, "o");
        dom.set_attr(o, "class", "x");
        let c0 = fold_copies_for_test();
        check(&dom, &sheets, "pass 2");
        let c1 = fold_copies_for_test();
        dom.set_attr(o, "class", "y");
        let before = fold_copies_for_test();
        let inc = cascade_via_stylo(&dom, &sheets, 800.0, 600.0);
        assert_eq!(
            fold_copies_for_test(),
            before,
            "an unchanged translucent subtree was deep-copied again"
        );
        let a = by_id(&dom, "a");
        assert_eq!(inc.get(&a).unwrap().opacity, 0.5);
        let _ = (c0, c1);
        // changing the ancestor's opacity re-folds the subtree
        let t = by_id(&dom, "t");
        dom.set_attr(t, "style", "opacity:.2");
        check(&dom, &sheets, "ancestor opacity changed");
        let inc = cascade_via_stylo(&dom, &sheets, 800.0, 600.0);
        assert_eq!(inc.get(&a).unwrap().opacity, 0.2);
    }

    /// USABLE.1.b.a (apnews): a later sibling of a moved node whose style a structural selector MIGHT
    /// have moved was re-walked whole (two subtrees of 11-13k nodes, ~2.5 s per pass). When its own
    /// style comes out unchanged the walk now leaves its subtree alone; the result equals the full
    /// cascade either way, and a sibling whose style DID move is still walked whole.
    #[test]
    fn a_sibling_whose_style_did_not_move_keeps_its_subtree_unwalked() {
        let _g = crate::incr::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let spans = "<span>x</span>".repeat(60);
        let html = format!(
            "<html><head><style>i ~ * {{ color: red }} i ~ .z {{ opacity: .5 }}</style></head><body>\
             <i id=f></i><i id=g></i><div id=big>{spans}</div><div id=z class=z><b>t</b></div></body></html>"
        );
        let mut dom = manuk_html::parse(&html);
        let sheets = MinimalCascade::collect_style_elements(&dom);
        let _ = cascade_via_stylo(&dom, &sheets, 800.0, 600.0);
        let (body, f) = (dom.parent(by_id(&dom, "g")).unwrap(), by_id(&dom, "f"));
        dom.remove_child(body, f);
        let pruned0 = PRUNED_SUBTREES.load(std::sync::atomic::Ordering::Relaxed);
        let walked = check(&dom, &sheets, "first sibling removed");
        let pruned = PRUNED_SUBTREES.load(std::sync::atomic::Ordering::Relaxed) - pruned0;
        assert!(pruned >= 1, "no subtree was pruned");
        assert!(
            walked < 40,
            "walked {walked} elements: #big was walked whole"
        );
    }

    /// USABLE.1.b.a.a.a.b (apnews): the MinimalCascade pass under the Stylo walk (16 s of 41 s over 300
    /// passes) walked every root's full subtree. It now follows the same prune set: a sibling whose
    /// style did not move keeps its old minimal entries, so the 60 spans are not re-derived.
    #[test]
    fn the_minimal_pass_does_not_rederive_a_pruned_sibling_subtree() {
        let _g = crate::incr::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let spans = "<span>x</span>".repeat(60);
        let html = format!(
            "<html><head><style>i ~ * {{ color: red }}</style></head><body>\
             <i id=f></i><i id=g></i><div id=big>{spans}</div></body></html>"
        );
        let mut dom = manuk_html::parse(&html);
        let sheets = MinimalCascade::collect_style_elements(&dom);
        let _ = cascade_via_stylo(&dom, &sheets, 800.0, 600.0);
        let (body, f) = (dom.parent(by_id(&dom, "g")).unwrap(), by_id(&dom, "f"));
        dom.remove_child(body, f);
        let d0 = crate::MINIMAL_DERIVED.load(std::sync::atomic::Ordering::Relaxed);
        check(&dom, &sheets, "first sibling removed");
        let d = crate::MINIMAL_DERIVED.load(std::sync::atomic::Ordering::Relaxed) - d0;
        assert!(
            d < 40,
            "minimal pass re-derived {d} nodes: #big walked whole"
        );
    }

    /// USABLE.1.b.a.a.a (apnews): a later sibling of a moved node that a DEEP structural compound
    /// reaches (`.q ~ div .s`: what `div` matches decides `.s` below it) was re-walked whole: on apnews
    /// two subtrees of 10-14k nodes per pass. It is now walked selectively: the root, the subjects of
    /// the compound below it and their ancestors, and the children of any element whose style moved
    /// (`.s` turns red, so its `<i>` inherits). Equal to the full cascade either way. Two arms: the root
    /// reached by sibling expansion (`#x` sits between), and the root whose own neighbour moved.
    #[test]
    fn a_deep_sibling_root_is_walked_only_toward_its_subjects() {
        let _g = crate::incr::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let spans = "<span><em>x</em></span>".repeat(60);
        for (between, what) in [("<x id=x></x>", "expansion"), ("", "neighbour")] {
            let html = format!(
                "<html><head><style>.q ~ div .s {{ color: red }} x {{ display: block }}</style></head><body>\
                 <p id=a class=q></p>{between}<div id=big>{spans}<b class=s><i>t</i></b></div></body></html>"
            );
            let mut dom = manuk_html::parse(&html);
            let sheets = MinimalCascade::collect_style_elements(&dom);
            let _ = cascade_via_stylo(&dom, &sheets, 800.0, 600.0);
            let a = by_id(&dom, "a");
            let body = dom.parent(a).unwrap();
            dom.remove_child(body, a);
            let walked = check(&dom, &sheets, what);
            assert!(
                walked < 30,
                "{what}: walked {walked} elements: #big was walked whole"
            );
        }
    }

    /// USABLE.1.b.a.a.a (apnews): `.main .q ~ div span` can only move spans below a `div` that sits
    /// under `.main`. A `div` outside it whose earlier sibling went away is no deep root: its 60 spans
    /// stay unwalked. Inside `.main` the same removal still restyles them (equal to the full cascade).
    #[test]
    fn a_deep_compound_needs_its_ancestors_before_it_rewalks_a_subtree() {
        let _g = crate::incr::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let spans = "<span>x</span>".repeat(60);
        let html = format!(
            "<html><head><style>.main .q ~ div span {{ color: red }}</style></head><body>\
             <section class=main><p id=in class=q></p><x></x><div>{spans}</div></section>\
             <p id=out class=q></p><x></x><div id=big>{spans}</div></body></html>"
        );
        let mut dom = manuk_html::parse(&html);
        let sheets = MinimalCascade::collect_style_elements(&dom);
        let _ = cascade_via_stylo(&dom, &sheets, 800.0, 600.0);
        let out = by_id(&dom, "out");
        let body = dom.parent(out).unwrap();
        dom.remove_child(body, out);
        let walked = check(&dom, &sheets, "outside .main");
        assert!(
            walked < 20,
            "walked {walked} elements: the spans outside .main were re-walked"
        );
        let inside = by_id(&dom, "in");
        let main = dom.parent(inside).unwrap();
        dom.remove_child(main, inside);
        let walked = check(&dom, &sheets, "inside .main");
        assert!(
            walked >= 60,
            "walked {walked}: the spans inside .main must be restyled"
        );
    }

    /// USABLE.1.b.a.a.a (apnews `div:nth-of-type(10) > div.T > div:nth-of-type(1) > div.X`): below a
    /// deep root only the elements the selector's chain can reach are subjects. `.q ~ div > section >
    /// span` reaches the one span inside `<section>`, not the 60 spans directly under the `div`.
    #[test]
    fn a_deep_root_restyles_only_subjects_its_child_chain_reaches() {
        let _g = crate::incr::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let spans = "<span>x</span>".repeat(60);
        let html = format!(
            "<html><head><style>.q ~ div > section > span {{ color: red }}</style></head><body>\
             <p id=a class=q></p><x></x><div id=big>{spans}<section><span>t</span></section></div></body></html>"
        );
        let mut dom = manuk_html::parse(&html);
        let sheets = MinimalCascade::collect_style_elements(&dom);
        let _ = cascade_via_stylo(&dom, &sheets, 800.0, 600.0);
        let a = by_id(&dom, "a");
        let body = dom.parent(a).unwrap();
        dom.remove_child(body, a);
        let walked = check(&dom, &sheets, "child chain");
        assert!(
            walked < 20,
            "walked {walked} elements: spans the chain cannot reach were walked"
        );
    }

    /// W7.H1.a.a.a (npr.org): the sized `@container` pass is incremental too, and must equal the
    /// full cascade: with `rem` under `html{font-size:62.5%}` (the walk starts below `<html>`), an
    /// animating element elsewhere, a sibling rule that only exists inside `@container`, an `<html>`
    /// class flip reaching only through `@container`, and a container that changes width.
    const CQ_HTML: &str = "<html><head><style>\
        html { font-size: 62.5% } #c { container-type: inline-size } .t { font-size: 2rem } \
        @keyframes f { from { opacity: 0 } to { opacity: 1 } } #an { animation: f 1s } \
        @container (min-width: 300px) { .m + p { margin-left: 9px } .on .t { color: red } \
          .t { letter-spacing: 1rem } } \
        </style></head><body><div id=an>a</div><div id=c><div id=d><span class=t>x</span></div>\
        <div id=s></div><p>y</p></div></body></html>";

    #[test]
    fn the_sized_container_pass_is_incremental_and_equals_the_full_cascade() {
        let _g = crate::incr::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut dom = manuk_html::parse(CQ_HTML);
        let sheets = MinimalCascade::collect_style_elements(&dom);
        let c = by_id(&dom, "c");
        let sizes = |w: f32| std::collections::HashMap::from([(c, (w, 100.0f32))]);
        let run =
            |dom: &Dom, w: f32| cascade_via_stylo_sized(dom, &sheets, 800.0, 600.0, Some(sizes(w)));
        let full =
            |dom: &Dom, w: f32| std::thread::scope(|s| s.spawn(|| run(dom, w)).join().unwrap());
        let check = |dom: &Dom, w: f32, incremental: bool, what: &str| {
            let before = crate::incr::incr_stats();
            let inc = run(dom, w);
            let after = crate::incr::incr_stats();
            for (n, cs) in &full(dom, w) {
                assert!(
                    inc.get(n) == Some(cs),
                    "{what}: node {n:?} <{}> differs from the full cascade",
                    dom.tag_name(*n).unwrap_or("#text")
                );
            }
            // `full` is one full pass of its own.
            if incremental {
                assert_eq!(after.0, before.0 + 1, "{what}: pass was not incremental");
            }
        };
        let _ = run(&dom, 400.0);
        let d = by_id(&dom, "d");
        let t = dom.create_text("z");
        let span = dom.create_element("span");
        dom.set_attr(span, "class", "t");
        dom.append_child(span, t);
        dom.append_child(d, span);
        check(
            &dom,
            400.0,
            true,
            "rem in a restyled subtree, beside an animation",
        );
        dom.set_attr(by_id(&dom, "s"), "class", "m");
        check(&dom, 400.0, true, "sibling rule inside @container");
        let html = dom
            .children(dom.root())
            .find(|&n| dom.is_element(n))
            .unwrap();
        dom.set_attr(html, "class", "on");
        check(
            &dom,
            400.0,
            false,
            "<html> class flip reaching through @container",
        );
        check(&dom, 200.0, true, "container narrowed");
        check(&dom, 400.0, true, "container widened");
    }

    /// W7.H8.e.a.a.a: a container resize restyles the cq-unit users below it, incrementally.
    #[test]
    fn a_resized_container_moves_cq_units_in_the_incremental_pass() {
        let _g = crate::incr::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dom = manuk_html::parse(
            "<html><head><style>#c { container-type: inline-size } #a { width: 50cqw }</style></head>\
             <body><div id=c><div><p id=a>x</p></div></div><p>a</p><p>b</p><p>c</p><p>d</p><p>e</p>\
             <p>f</p><p>g</p><p>h</p><p>i</p><p>j</p><p>k</p></body></html>",
        );
        let sheets = MinimalCascade::collect_style_elements(&dom);
        let (c, a) = (by_id(&dom, "c"), by_id(&dom, "a"));
        let run = |w: f32| {
            let sizes = std::collections::HashMap::from([(c, (w, 100.0f32))]);
            cascade_via_stylo_sized(&dom, &sheets, 800.0, 600.0, Some(sizes))[&a].width
        };
        assert_eq!(run(400.0), crate::Dim::Px(200.0));
        let before = crate::incr::incr_stats();
        assert_eq!(run(600.0), crate::Dim::Px(300.0));
        assert_eq!(
            crate::incr::incr_stats().0,
            before.0 + 1,
            "pass was not incremental"
        );
    }

    /// USABLE.1.b.a.a.a.a.a.b — tiny documents (iframes at another viewport) pass through the same
    /// thread-local slots; they must not evict the main document's cache, or its next restyle is a whole
    /// non-incremental cascade (apnews: 4-5 per load).
    #[test]
    fn tiny_documents_do_not_evict_the_main_documents_cache() {
        let _g = crate::incr::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut body = String::from("<style>p{color:red}</style>");
        for i in 0..200 {
            body.push_str(&format!("<div><p id=p{i}>x</p></div>"));
        }
        let mut main = manuk_html::parse(&body);
        let main_sheets = MinimalCascade::collect_style_elements(&main);
        let _ = cascade_via_stylo(&main, &main_sheets, 1024.0, 720.0);
        for (w, h) in [(300.0, 150.0), (300.0, 600.0), (300.0, 150.0)] {
            let tiny = manuk_html::parse("<p>hi</p>");
            let ts = MinimalCascade::collect_style_elements(&tiny);
            let _ = cascade_via_stylo(&tiny, &ts, w, h);
        }
        let p = by_id(&main, "p3");
        main.set_attr(p, "class", "z");
        let before = crate::incr::incr_stats();
        let _ = cascade_via_stylo(&main, &main_sheets, 1024.0, 720.0);
        assert_eq!(
            crate::incr::incr_stats().0,
            before.0 + 1,
            "the main document's restyle after tiny documents was not incremental"
        );
    }

    #[test]
    fn incremental_restyle_equals_full_cascade_after_mutations() {
        let _g = crate::incr::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut dom = manuk_html::parse(HTML);
        let sheets = MinimalCascade::collect_style_elements(&dom);
        let _ = cascade_via_stylo(&dom, &sheets, 800.0, 600.0); // primes the cache (a full pass)
        let total = dom.flat_descendants(dom.root()).len() as u64;

        // descendant combinator: the ancestor's class decides a descendant's colour
        let m = by_id(&dom, "m");
        dom.set_attr(m, "class", "");
        check(&dom, &sheets, "class removed (descendant selector)");
        dom.set_attr(m, "class", "a");
        check(&dom, &sheets, "class restored");

        // child combinator
        let o = by_id(&dom, "o");
        dom.set_attr(o, "class", "open");
        check(&dom, &sheets, "class added (child combinator)");

        // sibling / nth-child / last-child on insert and on remove
        let l = by_id(&dom, "l");
        let li = dom.create_element("li");
        let t = dom.create_text("4");
        dom.append_child(li, t);
        dom.append_child(l, li);
        check(&dom, &sheets, "li appended (sibling + nth + last-child)");
        let first = dom.first_child(l).unwrap();
        dom.detach(first);
        check(&dom, &sheets, "first li removed (nth-child parity flips)");

        // `:empty`
        let p2 = dom.children(o).nth(1).unwrap();
        let tx = dom.create_text("now not empty");
        dom.append_child(p2, tx);
        check(&dom, &sheets, "text added to an empty p (:empty)");

        // inline style on one leaf: must walk a handful, not the document
        let s = by_id(&dom, "s");
        dom.set_attr(s, "style", "color: green");
        let walked = check(&dom, &sheets, "inline style on a leaf");
        assert!(
            walked * 4 < total,
            "a one-leaf change walked {walked} of {total} elements"
        );
    }

    /// USABLE.1.b.a.a.a.b.b — the `:has()` supplement is bucketed by subject key and the property recovery
    /// reuses last pass's answer per node. Neither may change a result: every mutation here (a `:has()`
    /// subject gaining/losing its witness, a recovered property moving by inline style, a class key in a
    /// different case) must equal the from-scratch cascade.
    #[test]
    fn has_index_and_recovery_reuse_equal_full_cascade() {
        let _g = crate::incr::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut dom = manuk_html::parse(
            "<html><head><style>\
             .card:has(img) { background-color: red; margin-left: 7px }\
             section:has(> b) { opacity: .5 }\
             #hid:has(i) { color: blue }\
             :has(> u) { margin-top: 3px }\
             p { vertical-align: top } .v { visibility: hidden } li { list-style-type: square }\
             </style></head><body>\
             <div class=card id=c1><img id=im1><p>a</p></div><div class=card id=c2><p>b</p></div>\
             <section id=s1><i>x</i></section><div id=hid><p>c</p></div><ul><li>1</li><li>2</li></ul>\
             <p id=z1>z</p><p>1</p><p>2</p><p>3</p><p>4</p><p>5</p><p>6</p><p>7</p><p>8</p></body></html>",
        );
        let sheets = MinimalCascade::collect_style_elements(&dom);
        let _ = cascade_via_stylo(&dom, &sheets, 800.0, 600.0);
        let im1 = by_id(&dom, "im1");
        dom.detach(im1);
        check(&dom, &sheets, "has witness removed");
        let c2 = by_id(&dom, "c2");
        let img = dom.create_element("img");
        dom.append_child(c2, img);
        check(&dom, &sheets, "has witness added");
        let s1 = by_id(&dom, "s1");
        let b = dom.create_element("b");
        dom.append_child(s1, b);
        check(&dom, &sheets, "child-combinator has witness added");
        let hid = by_id(&dom, "hid");
        let i = dom.create_element("i");
        dom.append_child(hid, i);
        check(&dom, &sheets, "id-keyed has witness added");
        let u = dom.create_element("u");
        dom.append_child(hid, u);
        check(&dom, &sheets, "universal has witness added");
        let z1 = by_id(&dom, "z1");
        dom.set_attr(z1, "class", "v");
        check(&dom, &sheets, "recovered visibility moved by a class");
        dom.set_attr(z1, "style", "vertical-align: bottom");
        check(
            &dom,
            &sheets,
            "recovered vertical-align moved by inline style",
        );
        dom.set_attr(c2, "class", "CARD");
        check(&dom, &sheets, "class key in another case");
    }

    #[test]
    fn appended_sheet_and_later_siblings_equal_full_cascade() {
        let _g = crate::incr::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut dom = manuk_html::parse(
            "<html><head><style>.x ~ i { color: red }</style></head><body>\
             <div id=c><u>1</u><u id=x>2</u><i>3</i><i>4</i><i>5</i></div><p id=q class=k>z</p>\
             <p>a</p><p>b</p><p>c</p><p>d</p><p>e</p><p>f</p></body></html>",
        );
        let mut sheets = MinimalCascade::collect_style_elements(&dom);
        let _ = cascade_via_stylo(&dom, &sheets, 800.0, 600.0);
        let x = by_id(&dom, "x");
        dom.set_attr(x, "class", "x");
        check(&dom, &sheets, "class on an earlier sibling (~)");
        sheets.push(Stylesheet::parse(".k { color: green } i { opacity: .3 }"));
        let walked = check(&dom, &sheets, "sheet appended");
        assert!(walked < 8, "appended sheet re-walked {walked} elements");
    }

    #[test]
    fn html_class_flip_equals_full_cascade() {
        let _g = crate::incr::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut dom = manuk_html::parse(
            "<html class=nojs><head><style>.js .k { color: red } .nojs .k { color: blue } \
             .z:not(.js) { opacity: .4 } .nojs .q { color: green } p { margin-top: 1px }</style></head><body>\
             <p class=k>a</p><p id=w class=z>b</p><p class=q>c</p><p>d</p><p>e</p><p>f</p><p>g</p>\
             <p>h</p><p>i</p><p>j</p></body></html>",
        );
        let sheets = MinimalCascade::collect_style_elements(&dom);
        let _ = cascade_via_stylo(&dom, &sheets, 800.0, 600.0);
        let html = dom
            .children(dom.root())
            .find(|&c| dom.is_element(c))
            .unwrap();
        dom.set_attr(html, "class", "js");
        let walked = check(&dom, &sheets, "html class nojs -> js");
        assert!(walked <= 4, "html class flip walked {walked} elements");
    }

    /// W7.H6.1.a.a.a — the `client-js vector-feature` shape: rules reach `<html>` itself, but its own style
    /// is the same either way, so the flip stays incremental. When a flip DOES move the root font size
    /// (`rem`), the pass must stay full and equal the from-scratch cascade.
    #[test]
    fn html_class_flip_that_matches_html_but_keeps_its_style_stays_incremental() {
        let _g = crate::incr::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let body = "<p class=k>a</p><p>b</p><p>c</p><p>d</p><p>e</p><p>f</p><p>g</p><p>h</p><p>i</p><p>j</p>";
        let mut dom = manuk_html::parse(&format!(
            "<html class=nojs><head><style>html.nojs, html.js {{ color: #123456 }} \
             .js .k {{ color: red }} p {{ margin-top: 1rem }}</style></head><body>{body}</body></html>"
        ));
        let sheets = MinimalCascade::collect_style_elements(&dom);
        let _ = cascade_via_stylo(&dom, &sheets, 800.0, 600.0);
        let html = dom
            .children(dom.root())
            .find(|&c| dom.is_element(c))
            .unwrap();
        dom.set_attr(html, "class", "js");
        let walked = check(
            &dom,
            &sheets,
            "html class nojs -> js (html style unchanged)",
        );
        assert!(walked <= 3, "html class flip walked {walked} elements");

        let mut dom = manuk_html::parse(&format!(
            "<html class=nojs><head><style>html.js {{ font-size: 20px }} \
             p {{ margin-top: 1rem }}</style></head><body>{body}</body></html>"
        ));
        let sheets = MinimalCascade::collect_style_elements(&dom);
        let _ = cascade_via_stylo(&dom, &sheets, 800.0, 600.0);
        let html = dom
            .children(dom.root())
            .find(|&c| dom.is_element(c))
            .unwrap();
        dom.set_attr(html, "class", "js");
        let inc = cascade_via_stylo(&dom, &sheets, 800.0, 600.0);
        let full = full_fresh(&dom, &sheets);
        for (n, cs) in &full {
            assert!(
                inc.get(n) == Some(cs),
                "rem-moving flip: node {n:?} differs from full"
            );
        }
    }

    /// W7.H6.1.a.a.a.a.a.a — rules the MinimalCascade matcher cannot see (CSS nesting, `:any-link`) that
    /// name the `<html>` class must not leave descendants stale after the flip.
    #[test]
    fn html_class_flip_rules_the_matcher_cannot_see_are_not_stale() {
        let _g = crate::incr::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let body =
            "<div class=m>a</div><a href=/x>l</a><p>c</p><p>d</p><p>e</p><p>f</p><p>g</p><p>h</p>";
        for css in [
            ".js { .m { display: none } }",
            ".js a:any-link { display: none }",
            ".js { & a { display: none } }",
            "html.js { .m { display: none } }",
        ] {
            let mut dom = manuk_html::parse(&format!(
                "<html class=nojs><head><style>{css}</style></head><body>{body}</body></html>"
            ));
            let sheets = MinimalCascade::collect_style_elements(&dom);
            let _ = cascade_via_stylo(&dom, &sheets, 800.0, 600.0);
            let html = dom
                .children(dom.root())
                .find(|&c| dom.is_element(c))
                .unwrap();
            dom.set_attr(html, "class", "js");
            let inc = cascade_via_stylo(&dom, &sheets, 800.0, 600.0);
            let full = full_fresh(&dom, &sheets);
            for (n, cs) in &full {
                assert!(inc.get(n) == Some(cs), "{css}: node {n:?} is stale");
            }
        }
    }

    /// W7.H6.1.a.a.a.a.a — an `<html>` class flip that leaves `<html>`'s MinimalCascade style alone but
    /// moves what Stylo hands down from it must not reuse the descendants' styles.
    #[test]
    fn html_class_flip_the_minimal_cascade_cannot_see_is_not_reused() {
        let _g = crate::incr::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let body = "<div class=m>a</div><p>b</p><p>c</p><p>d</p><p>e</p><p>f</p><p>g</p><p>h</p>";
        for css in [
            "html.js { --d: none } .m { display: var(--d, block) }",
            "html.js { font-size: var(--s) } html { --s: 20px } .m { margin-top: 1rem }",
            "html.js { font-size: calc(10px + 1vw) } .m { margin-top: 1rem }",
            "html.js { writing-mode: vertical-rl }",
            "html.js { zoom: 2 }",
            "html.js { color-scheme: dark } .m { color: light-dark(red, blue) }",
        ] {
            let mut dom = manuk_html::parse(&format!(
                "<html class=nojs><head><style>{css}</style></head><body>{body}</body></html>"
            ));
            let sheets = MinimalCascade::collect_style_elements(&dom);
            let _ = cascade_via_stylo(&dom, &sheets, 800.0, 600.0);
            let html = dom
                .children(dom.root())
                .find(|&c| dom.is_element(c))
                .unwrap();
            dom.set_attr(html, "class", "js");
            let inc = cascade_via_stylo(&dom, &sheets, 800.0, 600.0);
            let full = full_fresh(&dom, &sheets);
            for (n, cs) in &full {
                assert!(inc.get(n) == Some(cs), "{css}: node {n:?} is stale");
            }
        }
        // W7.H6.1.a.a.a.a.b.a — Wikipedia's narrow-viewport block: a `calc()` breakpoint the class-flip
        // planner must evaluate, or the descendants the new class hides keep their old `display`.
        let mut dom = manuk_html::parse(&format!(
            "<html class=nojs><head><style>@media screen and (max-width: calc(100000px - 1px)) \
             {{ .js .m {{ display: none }} }}</style></head><body>{body}</body></html>"
        ));
        let sheets = MinimalCascade::collect_style_elements(&dom);
        let _ = cascade_via_stylo(&dom, &sheets, 800.0, 600.0);
        let html = dom
            .children(dom.root())
            .find(|&c| dom.is_element(c))
            .unwrap();
        dom.set_attr(html, "class", "js");
        let walked = check(&dom, &sheets, "class flip under a calc() breakpoint");
        assert!(walked <= 3, "html class flip walked {walked} elements");
        // `<html>` itself is still restyled when the pass stays incremental: its `::before` moved.
        let mut dom = manuk_html::parse(&format!(
            "<html class=nojs><head><style>@media screen and (min-width: calc(640px)) {{ html.js::before {{ content: 'x' }} }}</style></head><body>{body}</body></html>"
        ));
        let sheets = MinimalCascade::collect_style_elements(&dom);
        let _ = cascade_via_stylo(&dom, &sheets, 800.0, 600.0);
        let html = dom
            .children(dom.root())
            .find(|&c| dom.is_element(c))
            .unwrap();
        dom.set_attr(html, "class", "js");
        let walked = check(&dom, &sheets, "html::before appears with the class");
        assert!(walked <= 3, "html class flip walked {walked} elements");
    }
}
