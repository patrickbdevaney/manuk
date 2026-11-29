#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(s) = std::str::from_utf8(data) else { return };
    let _ = manuk_css::Stylesheet::parse(s);
    let _ = manuk_css::values::parse_color(s);
    let _ = manuk_css::values::parse_length_px(s, 16.0);
    let _ = manuk_css::values::parse_dim(s, 16.0);
    let _ = manuk_css::parse_background_images(s);
    let _ = manuk_css::parse_background_position(s, 16.0);
    let _ = manuk_css::parse_content_parts(s);
    let _ = manuk_css::parse_counter_list(s, 0);
});
