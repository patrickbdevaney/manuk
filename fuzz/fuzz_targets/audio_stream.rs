//! W7.WIP.1.a.a: hostile raw audio streams (`<audio src="x.mp3">`: MP3, FLAC, Ogg, WAV) through
//! `manuk_media::decode_audio_stream`. The input is the stream itself, so symphonia's probe,
//! its format readers, tag parsers and codecs all see mutated bytes.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // The sniffers route real fetches here; they see the same bytes.
    let _ = (manuk_media::sniff_mpeg_audio(data), manuk_media::sniff_audio_stream(data));
    let Ok(pcm) = manuk_media::decode_audio_stream(data) else {
        return;
    };
    // What a caller relies on: whole frames, and a bounded amount of them.
    assert!(pcm.samples.len() <= 1 << 28, "unbounded PCM: {} samples", pcm.samples.len());
    assert!(
        pcm.channels == 0 || pcm.samples.len() % usize::from(pcm.channels) == 0,
        "torn frame: {} samples, {} channels",
        pcm.samples.len(),
        pcm.channels
    );
});
