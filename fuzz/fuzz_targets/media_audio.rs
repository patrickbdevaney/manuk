//! W7.WIP.1.a: hostile audio packets through `manuk_media::decode_track` (Opus, Vorbis, AAC).
//!
//! Input byte 0, low two bits:
//! * 0: the rest is a container; demux it and decode every audio track.
//! * 1 Opus, 2 Vorbis, 3 AAC: the rest is `[channels u8][rate u8][repeat u8][config_len u16le][config]`
//!   then packets `[len u16le][bytes]`. No container in the way, so mutation reaches the codecs.
//!   `repeat` lists every packet that many extra times, as a sample table pointing at the same bytes can.
//!
//! W7.WIP.1.a.a.c: a track is cut to `MAX_PACKETS` packets, and Opus also to `MAX_OPUS_AUDIO` of
//! audio. Without that a two-byte packet stands for 120 ms of stereo, one input decodes up to 128 MiB
//! of PCM, and the run spends its time there. The PCM and packet-byte bounds that long tables reach
//! are tested in `engine/media/tests/hostile_audio.rs`, not here.
#![no_main]
use libfuzzer_sys::fuzz_target;
use manuk_media::{Sample, Track, TrackKind};

const MAX_PACKETS: usize = 16;
/// In units of 2.5 ms: 60 ms, three ordinary 20 ms packets. A longer single packet is still decoded.
const MAX_OPUS_AUDIO: u32 = 24;

/// Cuts the sample table to what one run can afford.
fn cut(track: &mut Track, buffer: &[u8]) {
    track.samples.truncate(MAX_PACKETS);
    if track.codec.as_deref() != Some("opus") {
        return;
    }
    let mut audio = 0;
    let fits = track.samples.iter().take_while(|s| {
        audio += buffer.get(s.byte_range()).map_or(0, opus_duration);
        audio <= MAX_OPUS_AUDIO
    });
    let fits = fits.count().max(1);
    track.samples.truncate(fits);
}

/// What an Opus packet's TOC says it lasts (RFC 6716 3.1), in units of 2.5 ms.
fn opus_duration(packet: &[u8]) -> u32 {
    let Some(&toc) = packet.first() else {
        return MAX_OPUS_AUDIO; // an empty packet is concealed for as long as is asked: it fills the budget
    };
    let config = usize::from(toc >> 3);
    let frame = match config {
        0..=11 => [4, 8, 16, 24][config % 4],
        12..=15 => [4, 8][config % 2],
        _ => [1, 2, 4, 8][config % 4],
    };
    let frames = match toc & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => packet.get(1).map_or(0, |b| u32::from(b & 63)),
    };
    (frame * frames).min(MAX_OPUS_AUDIO)
}

fuzz_target!(|data: &[u8]| {
    let Some((&mode, rest)) = data.split_first() else {
        return;
    };
    let codec = match mode & 3 {
        0 => {
            if let Ok(movie) = manuk_media::demux(rest) {
                for mut t in movie.tracks.into_iter().filter(|t| t.kind == TrackKind::Audio) {
                    cut(&mut t, rest);
                    check(manuk_media::decode_track(&t, rest));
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
        if samples.len() >= MAX_PACKETS {
            break;
        }
    }
    let mut track = Track {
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
    cut(&mut track, packets);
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
