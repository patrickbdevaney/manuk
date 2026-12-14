//! W7.H8.e.a.a — github.com's hero `<video>` (HeroSequence__video) laid out 0x0: its box sits in a
//! `container-type:inline-size` wrapper whose content has `inline-size:calc(min(100cqw - 4rem, 71.25rem) - 2px)`
//! inside a grid surface inside a flex row. The video (`width:100%;aspect-ratio`) must get a non-zero box.
use manuk_text::FontContext;

fn video_box(css: &str) -> (f32, f32) {
    let html = format!(
        "<style>{css}</style><div class=seq><div class=prod><div class=media><div class=ui><div class=surface>\
         <div class=content><video class=v src=a.mp4></video></div></div></div></div></div></div>"
    );
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(&html, "https://example.test/", &fonts, 1024.0);
    let v = page.dom().find_first("video").expect("video");
    let r = page.node_rects()[&v];
    if std::env::var_os("FIXDIAG").is_some() {
        let mut c = Some(v);
        while let Some(n) = c {
            let rr = page
                .node_rects()
                .get(&n)
                .map(|r| (r.x, r.y, r.width, r.height));
            eprintln!(
                "anc {:?} {:?} w={:?}",
                page.dom().tag_name(n),
                rr,
                page.styles_of(n).map(|s| s.width)
            );
            c = page.dom().parent(n);
        }
    }
    (r.width, r.height)
}

const BASE: &str = ".seq{--w:34rem;inline-size:100%;container-type:inline-size}\
 .prod{display:flex;width:100%}.media{display:flex}\
 .ui{display:inline-grid;min-width:0;flex-shrink:0;position:relative}\
 .surface{border:1px solid #ccc;display:grid;min-width:0;overflow:hidden}\
 .v{aspect-ratio:1600/1078;width:100%;height:auto;display:block}";

#[test]
fn var_inline_size_content_gives_video_a_box() {
    let (w, h) = video_box(&format!(
        "{BASE}.content{{inline-size:calc(var(--w) - 2px)}}"
    ));
    assert!(w > 100.0 && h > 50.0, "got {w}x{h}");
}

#[test]
fn cqw_min_inline_size_content_gives_video_a_box() {
    let (w, h) = video_box(&format!(
        "{BASE}.content{{inline-size:calc(var(--w) - 2px)}}\
         .content{{inline-size:calc(min(100cqw - 4rem, 71.25rem) - 2px)}}"
    ));
    assert!(w > 100.0 && h > 50.0, "got {w}x{h}");
}

#[test]
fn media_range_cqw_min_inline_size_content_gives_video_a_box() {
    let (w, h) = video_box(&format!(
        "{BASE}.content{{inline-size:calc(var(--w) - 2px)}}\
         @media (width>=544px){{.content{{inline-size:calc(min(100cqw - 4rem, 71.25rem) - 2px)}}}}"
    ));
    assert!(w > 100.0 && h > 50.0, "got {w}x{h}");
}

const REAL_VARS: &str =
    ".seq{--brand-borderWidth-thin:max(1px, .0625rem);--base-size-64:4rem;--heroMediaWidth:34rem}";

#[test]
fn max_border_width_var_in_calc_gives_video_a_box() {
    let (w, h) = video_box(&format!("{BASE}{REAL_VARS}.content{{inline-size:calc(var(--heroMediaWidth) - var(--brand-borderWidth-thin) * 2)}}"));
    assert!(w > 100.0 && h > 50.0, "got {w}x{h}");
}

#[test]
fn real_github_rules_give_video_a_box() {
    let (w, h) = video_box(&format!(
        "{BASE}{REAL_VARS}.content{{inline-size:calc(var(--heroMediaWidth) - var(--brand-borderWidth-thin) * 2)}}\
         @media (width>=544px){{.content{{inline-size:calc(min(100cqw - var(--base-size-64), 71.25rem) - var(--brand-borderWidth-thin) * 2)}}}}"
    ));
    assert!(w > 100.0 && h > 50.0, "got {w}x{h}");
    assert!(w > 900.0, "cqw rule should win at 1024px: got {w}");
}
