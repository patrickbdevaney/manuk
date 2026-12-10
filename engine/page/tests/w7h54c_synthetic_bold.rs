//! # W7.H5.4.c — a bold request on a regular-only web family paints emboldened, like Chrome
//!
//! nasa.gov declares one 400 face per family and sets headings at 700. Chrome synthesizes bold
//! (requested >= 600, face < 600); the engine painted the regular outlines, so every such heading
//! was visibly thinner. Gate: same text, same face, weight 700 vs 400 — ink must grow, layout
//! width must not, and a face that DECLARES 700 must not be emboldened twice.
use manuk_text::FontContext;

const W: u32 = 700;
const H: u32 = 120;
const REG: &[u8] = include_bytes!("../../../demo/fonts/LiberationSans-Regular.ttf");
const BOLD: &[u8] = include_bytes!("../../../demo/fonts/LiberationSans-Bold.ttf");

fn ink(weight: u32, face_decl: (u16, u16), bytes: &[u8]) -> (u64, f32) {
    let fonts = FontContext::new();
    fonts.register_named_font("W", bytes.to_vec(), Some(face_decl));
    let html = format!(
        "<!doctype html><style>body{{margin:0;background:#fff}}\
         h1{{font:{weight} 40px W,sans-serif;margin:10px;display:inline-block;color:#000}}</style>\
         <body><h1 id=h>Read NASA's latest news</h1></body>"
    );
    let page = manuk_page::Page::load(&html, "https://z.test/", &fonts, W as f32);
    let px = page.paint(&fonts, W, H).rgba_bytes().to_vec();
    let dark: u64 = px
        .chunks(4)
        .map(|p| 255 - ((p[0] as u64 + p[1] as u64 + p[2] as u64) / 3))
        .sum();
    let mut maxx = 0u32;
    for (i, p) in px.chunks(4).enumerate() {
        if p[0] < 128 {
            maxx = maxx.max(i as u32 % W);
        }
    }
    let w = maxx as f32;
    (dark, w)
}

#[test]
fn a_regular_only_family_asked_for_700_paints_more_ink_than_at_400() {
    let (i400, w400) = ink(400, (400, 400), REG);
    let (i700, w700) = ink(700, (400, 400), REG);
    assert!(
        (w400 - w700).abs() <= 3.0,
        "layout width unchanged: {w400} vs {w700}"
    );
    assert!(
        i700 as f64 > i400 as f64 * 1.10,
        "synthetic bold ink {i700} vs regular {i400}"
    );
}

#[test]
fn a_family_that_declares_700_is_not_emboldened_again() {
    let (decl, _) = ink(700, (700, 700), BOLD);
    let (reg_asked_700, _) = ink(700, (400, 400), BOLD); // control: same bytes, declared 400 -> synth
    assert!(
        reg_asked_700 as f64 > decl as f64 * 1.05,
        "{reg_asked_700} vs {decl}"
    );
}
