//! **W7.H5 — the human view paints CSS `url()` backgrounds.**
//!
//! The window builds its page with ZERO network calls and fetches images on a post-paint task:
//! `pending_image_urls` (only `<img src>` / `<video poster>`) -> `fetch_image_urls_with_raw` ->
//! `apply_images_by_url`. Nothing on that path ever fetched a `background-image: url(...)`, so every hero
//! photo, sprite and logo drawn as a background stayed blank in the GUI (usa.gov's flag banner was a white
//! box). The agent load paths had `fetch_and_apply_background_images`; the human path never called it.
//!
//! This gate drives the window's exact calls: `pending_background_urls` must name the url, and
//! `apply_images_by_url` must bind it so the box paints. Red with the bind removed (pixel stays white),
//! and red if an `<img>` with its own background loses its src bitmap to the background.

use manuk_page::Page;
use manuk_text::FontContext;

const GREEN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><rect width="40" height="40" fill="rgb(0,192,0)"/></svg>"#;
const BLUE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><rect width="40" height="40" fill="rgb(0,0,192)"/></svg>"#;

fn px(c: &manuk_paint::Canvas, w: u32, x: u32, y: u32) -> [u8; 3] {
    let b = c.rgba_bytes();
    let i = ((y * w + x) * 4) as usize;
    [b[i], b[i + 1], b[i + 2]]
}

#[test]
fn the_human_path_fetches_and_paints_css_url_backgrounds() {
    let dir = std::env::temp_dir().join(format!("manuk-w7h5-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("green.svg"), GREEN).unwrap();
    std::fs::write(dir.join("blue.svg"), BLUE).unwrap();
    let html = r#"<!doctype html><style>body{margin:0}
        .hero{width:200px;height:100px}
        @media (min-width: 300px) { .hero{background-image:url(green.svg)} }
        img{display:block;width:40px;height:40px;background-image:url(green.svg)}
        </style><div class=hero></div><img src="blue.svg">"#;
    let base = format!("file://{}/index.html", dir.display());
    let fonts = FontContext::new();
    let w = 400u32;
    let mut page = Page::load(html, &base, &fonts, w as f32);

    let before = page.paint(&fonts, w, 200);
    assert_eq!(
        px(&before, w, 100, 50),
        [255, 255, 255],
        "control: nothing fetched yet"
    );

    let urls = page.pending_background_urls();
    assert!(
        urls.iter().any(|u| u.ends_with("green.svg")),
        "the window's worklist must name the background url; got {urls:?}"
    );
    // Two rounds, backgrounds FIRST (the window re-runs its image task as scripts add nodes, so a
    // background can land before an `<img>`'s src): the img's own bitmap must still win its slot.
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let fetched = rt.block_on(manuk_page::fetch_image_urls(urls));
    let mut filled = page.apply_images_by_url(fetched, &fonts, w as f32);
    let srcs = page.pending_image_urls();
    let fetched = rt.block_on(manuk_page::fetch_image_urls(srcs));
    filled += page.apply_images_by_url(fetched, &fonts, w as f32);
    let after = page.paint(&fonts, w, 200);
    let hero = px(&after, w, 100, 50);
    let img = px(&after, w, 20, 120);
    let _ = std::fs::remove_dir_all(&dir);
    println!("W7H5 filled={filled} hero={hero:?} img={img:?}");
    assert!(
        hero[1] > 150 && hero[0] < 60 && hero[2] < 60,
        "the .hero box must paint its url() background (green); got {hero:?}"
    );
    assert!(
        img[2] > 150 && img[1] < 60,
        "an <img> keeps its own src bitmap (blue), never its CSS background; got {img:?}"
    );
    assert!(
        page.pending_background_urls().is_empty(),
        "a bound background is not wanted again"
    );
}
