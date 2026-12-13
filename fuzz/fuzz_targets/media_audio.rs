//! W7.WIP.1.a: hostile audio packets through `manuk_media::decode_track` (Opus, Vorbis, AAC).
//!
//! Input byte 0, low two bits:
//! * 0: the rest is a container; demux it and decode every audio track.
//! * 1 Opus, 2 Vorbis, 3 AAC: the rest is `[channels u8][rate u8][repeat u8][config_len u16le][config]`
//!   then packets `[len u16le][bytes]`. No container in the way, so mutation reaches the codecs.
//!   `repeat` lists every packet that many extra times, as a sample table pointing at the same bytes can.
#![no_main]
use libfuzzer_sys::fuzz_target;
use manuk_media::{Sample, Track, TrackKind};

fuzz_target!(|data: &[u8]| {
    let Some((&mode, rest)) = data.split_first() else {
        return;
    };
    let codec = match mode & 3 {
        0 => {
            if let Ok(movie) = manuk_media::demux(rest) {
                for t in movie.tracks.iter().filter(|t| t.kind == TrackKind::Audio) {
                    check(manuk_media::decode_track(t, rest));
                }
            }
            return;
        }
        1 => "opus",
        2 => "vorbis",
        _ => "mp4a.40.2",
    };
    if rest.len() < 5 {
        return;
    }
    let channels = u16::from(rest[0]);
    let sample_rate = [8_000, 22_050, 44_100, 48_000, 96_000, 0, 1, u32::MAX][usize::from(rest[1] & 7)];
    let repeat = usize::from(rest[2]);
    let config_len = usize::from(u16::from_le_bytes([rest[3], rest[4]]));
    let rest = &rest[5..];
    let (config, packets) = rest.split_at(config_len.min(rest.len()));

    let mut samples = Vec::new();
    let mut at = 0usize;
    while at + 2 <= packets.len() {
        let len = usize::from(u16::from_le_bytes([packets[at], packets[at + 1]]));
        at += 2;
        let len = len.min(packets.len() - at);
        for _ in 0..=repeat {
            samples.push(Sample {
                id: samples.len() as u32,
                is_sync: true,
                offset: at as u64,
                size: len as u64,
                timescale: 48_000,
                decode_timestamp: 0,
                presentation_timestamp: 0,
                duration: 960,
            });
        }
        at += len;
    }
    let track = Track {
        id: 1,
        kind: TrackKind::Audio,
        codec: Some(codec.into()),
        width: 0,
        height: 0,
        channels,
        sample_rate,
        timescale: 48_000,
        duration: 0,
        codec_config: (config_len > 0).then(|| config.to_vec()),
        samples,
    };
    check(manuk_media::decode_track(&track, packets));
});

/// What a caller relies on: whole frames, and a bounded amount of them.
fn check(pcm: Result<manuk_media::Pcm, manuk_media::DecodeError>) {
    let Ok(pcm) = pcm else { return };
    assert!(pcm.samples.len() <= 1 << 28, "unbounded PCM: {} samples", pcm.samples.len());
    assert!(
        pcm.channels == 0 || pcm.samples.len() % usize::from(pcm.channels) == 0,
        "torn frame: {} samples, {} channels",
        pcm.samples.len(),
        pcm.channels
    );
}
