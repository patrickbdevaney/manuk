//! FL.H1.2.a: an inline `<svg>` paints the colours the page's CSS gives it through `var()` and
//! `currentColor`, and usvg is handed nothing it has to reject. RED: make
//! `svg_style::needs_style` return `false` and every probe below paints black or nothing.

use manuk_text::FontContext;
use std::sync::Mutex;

/// Everything logged through `log`, which is how usvg reports a value it cannot parse.
struct Capture(Mutex<String>);

impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, record: &log::Record) {
        self.0
            .lock()
            .unwrap()
            .push_str(&format!("{}\n", record.args()));
    }
    fn flush(&self) {}
}

static LOG: Capture = Capture(Mutex::new(String::new()));

#[test]
fn inline_svg_paints_css_var_and_current_color() {
    log::set_logger(&LOG).unwrap();
    log::set_max_level(log::LevelFilter::Warn);

    // One 40x40 full-bleed square per form met on real sites, left to right.
    let square = |svg_attrs: &str, inner: &str| {
        format!(
            r#"<svg {svg_attrs} width="40" height="40" viewBox="0 0 10 10" style="display:block;float:left">{inner}</svg>"#
        )
    };
    let rect = |attrs: &str| format!(r#"<rect width="10" height="10" {attrs}/>"#);
    let body = [
        square("", &rect(r#"fill="var(--x)""#)),
        square("fill=\"currentColor\" class=\"c\"", &rect("")),
        square("", &rect(r#"style="fill:var(--missing, var(--x))""#)),
        square(
            "class=\"c\"",
            &format!(
                r#"<g style="color:currentColor">{}</g>"#,
                rect(r#"fill="currentColor""#)
            ),
        ),
        square(
            "",
            &rect(r#"fill="var(--missing, currentcolor)" class="c""#),
        ),
        square(
            "",
            &format!("<style>rect{{fill:var(--x)}}</style>{}", rect("")),
        ),
        square("style=\"--y:#00f\"", &rect(r#"fill="var(--y)""#)),
    ]
    .concat();
    let html = format!(
        r#"<!doctype html><style>:root{{--x:#ff0000}} .c{{color:rgb(0,128,0)}}</style><body style="margin:0">{body}</body>"#
    );

    let fonts = FontContext::new();
    let page = manuk_page::Page::load(&html, "https://svgcss.test/", &fonts, 400.0);
    let canvas = page.paint(&fonts, 400, 100);
    let px = canvas.rgba_bytes();
    let got: Vec<[u8; 3]> = (0..7)
        .map(|k| {
            let i = (20 * 400 + k * 40 + 20) * 4;
            [px[i], px[i + 1], px[i + 2]]
        })
        .collect();
    let (red, green, blue) = ([255, 0, 0], [0, 128, 0], [0, 0, 255]);
    let log = LOG.0.lock().unwrap().clone();
    assert!(
        !log.contains("Failed to parse"),
        "usvg rejected a value:\n{log}"
    );
    assert_eq!(got, [red, green, red, green, green, red, blue]);
}
