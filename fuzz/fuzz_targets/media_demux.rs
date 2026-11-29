#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = manuk_media::demux(data);
    if let Ok(s) = std::str::from_utf8(data) {
        let _ = manuk_media::vtt::VttTrack::parse(s);
    }
});
