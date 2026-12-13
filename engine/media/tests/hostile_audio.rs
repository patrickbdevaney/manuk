//! W7.WIP.1.a: hostile audio packets must come back as a `Result` with bounded PCM.
//! The repro is `fuzz/fuzz_targets/media_audio.rs` packet mode; its row is in
//! `docs/sprint/w7/SECURITY-SCORECARD.md`.

use manuk_media::{decode_track, Sample, Track, TrackKind};

fn opus_track(offsets: impl Iterator<Item = (u64, u64)>) -> Track {
    Track {
        id: 1,
        kind: TrackKind::Audio,
        codec: Some("opus".into()),
        width: 0,
        height: 0,
        channels: 2,
        sample_rate: 48_000,
        timescale: 48_000,
        duration: 0,
        codec_config: None,
        samples: offsets
            .enumerate()
            .map(|(i, (offset, size))| Sample {
                id: i as u32,
                is_sync: true,
                offset,
                size,
                timescale: 48_000,
                decode_timestamp: 0,
                presentation_timestamp: 0,
                duration: 5760,
            })
            .collect(),
    }
}

/// Two bytes that stand for 120 ms of stereo: TOC (SILK, 60 ms, code 3), then "2 empty frames".
const TINY: [u8; 2] = [0x1b, 0x02];

#[test]
fn tiny_packets_cannot_ask_for_gigabytes() {
    // 20 000 distinct two-byte packets, 40 KB of input, would be 920 MB of PCM.
    let buffer = TINY.repeat(20_000);
    let track = opus_track((0..20_000).map(|i| (i * 2, 2)));
    let pcm = decode_track(&track, &buffer).expect("the packets are valid");
    assert!(
        pcm.samples.len() <= 1 << 25,
        "PCM not bounded: {} samples",
        pcm.samples.len()
    );
    // And the bound cuts the tail, it does not drop the track.
    assert!(pcm.samples.len() > (1 << 25) - 11_520);
}

#[test]
fn a_table_that_lists_the_same_bytes_again_and_again_is_cut() {
    // Code 3 with padding: 4 000 bytes of packet standing for the same 120 ms.
    let mut buffer = vec![0x1b, 0x42];
    buffer.extend([255; 15]);
    buffer.push(188); // 15 * 254 + 188 = 3998 padding bytes
    buffer.resize(2 + 16 + 3998, 0);
    let len = buffer.len() as u64;
    let track = opus_track((0..2_000).map(|_| (0, len)));
    let pcm = decode_track(&track, &buffer).expect("the packet is valid");
    let decoded = pcm.frames() / 5760;
    assert!(
        (1..=20).contains(&decoded),
        "{decoded} packets decoded from a buffer that holds one"
    );
}

#[test]
fn every_fuzz_repro_is_survived() {
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/sprint/w7/fuzz-repros/media_audio"
    );
    let mut seen = 0;
    for entry in std::fs::read_dir(dir).expect("repro directory") {
        let data = std::fs::read(entry.expect("repro entry").path()).expect("repro");
        // Packet mode of the fuzz target: mode, channels, rate, repeat, config length, rest.
        match data[0] & 3 {
            1 => opus_bomb(&data),
            2 => vorbis_setup(&data),
            mode => panic!("no replay for mode {mode}"),
        }
        seen += 1;
    }
    assert_eq!(seen, 2, "a repro was added or lost: update this test");
}

fn opus_bomb(data: &[u8]) {
    assert_eq!(data[3..6], [255, 0, 0]); // repeat 255, no config
    let packets = &data[6..];
    let mut table = Vec::new();
    for at in (0..packets.len()).step_by(4) {
        table.extend([(at as u64 + 2, 2u64); 256]);
    }
    let pcm = decode_track(&opus_track(table.into_iter()), packets).expect("valid packets");
    assert!(
        pcm.samples.len() <= 1 << 25,
        "{} samples",
        pcm.samples.len()
    );
}

/// W7.WIP.1.a.a.c: a length-ordered Vorbis codebook that counts past 32-bit codewords. The setup
/// header is all there is (the fuzzer's config length runs past the end of the file, and there are
/// no packets), so the panic was in building the decoder.
fn vorbis_setup(data: &[u8]) {
    let mut track = opus_track(std::iter::empty());
    track.codec = Some("vorbis".into());
    track.channels = 1;
    track.sample_rate = 8_000;
    track.codec_config = Some(data[6..].to_vec());
    assert!(decode_track(&track, &[]).is_err());
}

/// W7.WIP.1.a.a: the `audio_stream` fuzz repros (raw streams, `decode_audio_stream`). Each file is a
/// stream exactly as a server could send it. Coming back at all is the property.
#[test]
fn every_raw_stream_repro_is_survived() {
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/sprint/w7/fuzz-repros/audio_stream"
    );
    let mut seen = 0;
    for entry in std::fs::read_dir(dir).expect("repro directory") {
        let data = std::fs::read(entry.expect("repro entry").path()).expect("repro");
        if let Ok(pcm) = manuk_media::decode_audio_stream(&data) {
            assert!(
                pcm.samples.len() <= 1 << 25,
                "{} samples",
                pcm.samples.len()
            );
        }
        seen += 1;
    }
    assert_eq!(seen, 1, "a repro was added or lost: update this test");
}

/// A WAV `fmt ` chunk whose channel count times sample width overflows 16 bits.
#[test]
fn a_wav_header_with_absurd_channels_is_an_error() {
    let mut wav = b"RIFF\x24\0\0\0WAVEfmt \x10\0\0\0".to_vec();
    wav.extend(1u16.to_le_bytes()); // PCM
    wav.extend(u16::MAX.to_le_bytes()); // channels
    wav.extend(48_000u32.to_le_bytes()); // sample rate
    wav.extend(192_000u32.to_le_bytes()); // bytes per second
    wav.extend(4u16.to_le_bytes()); // block align
    wav.extend(32u16.to_le_bytes()); // bits per sample
    wav.extend(b"data\0\0\0\0");
    assert!(manuk_media::decode_audio_stream(&wav).is_err());
}
