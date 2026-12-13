//! # AAC decode — media step M4
//!
//! Demux (M3) found the audio and said what it is. This turns it into PCM.
//!
//! **Borrowed, not built** (`docs/loop/MEDIA.md`, the standing rule): `symphonia` does the AAC
//! decode. Its role is confined to exactly that — the crate is pulled in with
//! `default-features = false, features = ["aac"]`, because its ISO-MP4 demuxer is audio-only (its
//! video `SampleEntry` is commented out, MEDIA.md trap #1) and acquiring it silently is how a
//! project ends up with two demuxers that disagree. Demux is [`crate::demux`]'s job; decode is this
//! module's; neither reaches into the other.
//!
//! **What this does not do: play.** There is no audio device here. Turning PCM into sound is
//! `cpal`'s job and a separate step, deliberately — a device is not headlessly gateable, and
//! bundling it would mean the decode could only be proven by listening to it. What *is* gateable,
//! and what the gate asserts, is that the decoded PCM is the right length: the frame count must
//! equal the track's declared duration in its own timescale. That is a claim about correctness
//! rather than about whether a function ran.

use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoderOptions};
use symphonia::core::packet::PacketRef;

use crate::{Track, TrackKind};

/// Decoded PCM.
#[derive(Debug, Clone)]
pub struct Pcm {
    /// Interleaved samples, `channels` per frame, in `[-1.0, 1.0]`.
    ///
    /// Interleaved rather than planar because that is what an audio device consumes; keeping it
    /// planar here would mean interleaving at the device boundary on every callback, in the one
    /// place with a hard deadline.
    pub samples: Vec<f32>,
    pub channels: u16,
    pub sample_rate: u32,
}

impl Pcm {
    /// One frame is one sample per channel — the unit a timeline is measured in.
    pub fn frames(&self) -> usize {
        if self.channels == 0 {
            0
        } else {
            self.samples.len() / self.channels as usize
        }
    }

    pub fn duration_seconds(&self) -> f64 {
        if self.sample_rate == 0 {
            0.0
        } else {
            self.frames() as f64 / self.sample_rate as f64
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    /// The track is not audio, or is an audio codec with no decoder here.
    Unsupported(String),
    /// The track carries no decoder configuration, so no packet can be interpreted.
    MissingConfig,
    /// The decoder rejected the stream.
    Failed(String),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DecodeError::Unsupported(c) => write!(f, "no audio decoder for {c}"),
            DecodeError::MissingConfig => write!(f, "track has no decoder configuration"),
            DecodeError::Failed(m) => write!(f, "decode failed: {m}"),
        }
    }
}

impl std::error::Error for DecodeError {}

/// The most PCM one decode may produce, in samples (1 GiB of `f32`; ~46 min of 48 kHz stereo).
const MAX_PCM_SAMPLES: usize = 1 << 28;
/// What any input may expand to however small it is (128 MiB of `f32`).
const PCM_FLOOR_SAMPLES: usize = 1 << 25;
/// Above the floor, samples allowed per input byte. Speech-rate Opus is about 64.
const PCM_SAMPLES_PER_BYTE: usize = 256;

/// The output bound for an input of `len` bytes. A compressed packet of two bytes can stand for
/// 120 ms of audio, and a sample table lists packets for next to nothing, so the input alone does
/// not bound the output: without this a 2 KiB file asks for gigabytes (W7.WIP.1.a). A stream that
/// reaches it is cut there, and what decoded still plays.
fn pcm_budget(len: usize) -> usize {
    len.saturating_mul(PCM_SAMPLES_PER_BYTE)
        .clamp(PCM_FLOOR_SAMPLES, MAX_PCM_SAMPLES)
}

/// The byte ranges of a track's packets, in decode order.
///
/// Packets of a real file do not overlap, so together they are no longer than the buffer. A sample
/// table may point every entry at the same bytes, which makes the work quadratic in the file; the
/// walk ends once it has handed out twice the buffer.
fn packets<'a>(
    track: &'a Track,
    len: usize,
) -> impl Iterator<Item = (&'a crate::Sample, std::ops::Range<usize>)> {
    let mut budget = len.saturating_mul(2).saturating_add(1 << 16);
    track
        .samples
        .iter()
        .map(|s| (s, s.byte_range()))
        .filter(move |(_, r)| r.end <= len)
        .map_while(move |(s, r)| {
            budget = budget.checked_sub(r.len())?;
            Some((s, r))
        })
}

/// Can this track's audio be decoded here? The honest answer to `isTypeSupported`, for audio.
///
/// AAC (`mp4a.*`), Opus and Vorbis (WebM tracks). FLAC and AC-3 in a container track are not wired
/// up, so they answer `false` rather than being accepted and then failing mid-stream.
pub fn can_decode(track: &Track) -> bool {
    track.kind == TrackKind::Audio
        && track
            .codec
            .as_deref()
            .is_some_and(|c| c.starts_with("mp4a.") || c == "opus" || c == "vorbis")
}

/// Opus track: each sample is one raw Opus packet. `CodecPrivate` is an `OpusHead` (RFC 7845 §5.1):
/// channel count at byte 9, pre-skip (48 kHz samples, LE u16) at bytes 10..12. Opus always decodes
/// at 48 kHz here. Pre-skip is trimmed off the front; the encoder delay is not audible signal.
fn decode_opus_track(track: &Track, buffer: &[u8]) -> Result<Pcm, DecodeError> {
    const RATE: i32 = 48_000;
    let (mut channels, mut pre_skip) = (track.channels as usize, 0usize);
    if let Some(h) = track.codec_config.as_deref() {
        if h.len() >= 12 && &h[..8] == b"OpusHead" {
            channels = h[9] as usize;
            pre_skip = u16::from_le_bytes([h[10], h[11]]) as usize;
        }
    }
    if !(1..=2).contains(&channels) {
        return Err(DecodeError::Unsupported(format!(
            "opus with {channels} channels"
        )));
    }
    let mut dec = opus_pure::OpusDecoder::new(RATE, channels)
        .map_err(|e| DecodeError::Failed(format!("{e:?}")))?;
    let mut out: Vec<f32> = Vec::new();
    let mut frame = vec![0f32; 5760 * channels]; // 120 ms, the longest Opus packet
    let mut decoded = 0usize;
    let limit = pcm_budget(buffer.len());
    for (_, range) in packets(track, buffer.len()) {
        // The damaged-packet rule of `decode_track`: drop the packet, keep the stream.
        let Ok(n) = dec.decode(&buffer[range], 5760, &mut frame) else {
            continue;
        };
        decoded += 1;
        if out.len() + n * channels > limit {
            tracing::warn!("opus track cut at {limit} PCM samples");
            break;
        }
        out.extend_from_slice(&frame[..n * channels]);
    }
    if decoded == 0 {
        return Err(DecodeError::Failed(
            "no packet in the track could be decoded".into(),
        ));
    }
    out.drain(..(pre_skip * channels).min(out.len()));
    Ok(Pcm {
        samples: out,
        channels: channels as u16,
        sample_rate: RATE as u32,
    })
}

/// Decode every sample of an audio track into interleaved PCM.
///
/// `buffer` is the same byte buffer the track was demuxed from — sample offsets are absolute
/// within it.
///
/// **A packet that fails to decode does not abort the stream.** A real stream can carry a damaged
/// packet, and an adaptive one is routinely appended mid-GOP; dropping the frame and continuing is
/// what a player does, and aborting would turn one bad packet into silence for the whole track. If
/// *nothing* decodes, that is a real failure and is reported as one.
pub fn decode_track(track: &Track, buffer: &[u8]) -> Result<Pcm, DecodeError> {
    if !can_decode(track) {
        return Err(DecodeError::Unsupported(
            track.codec.clone().unwrap_or_else(|| "unknown".into()),
        ));
    }
    if track.codec.as_deref() == Some("opus") {
        return decode_opus_track(track, buffer);
    }
    let config = track
        .codec_config
        .as_ref()
        .ok_or(DecodeError::MissingConfig)?;

    let mut params = AudioCodecParameters::new();
    // `vorbis`: WebM's `CodecPrivate` is the Xiph-laced ident+comment+setup, which symphonia's
    // Vorbis decoder accepts as extra data directly.
    params.codec = if track.codec.as_deref() == Some("vorbis") {
        symphonia::core::codecs::audio::well_known::CODEC_ID_VORBIS
    } else {
        symphonia::core::codecs::audio::well_known::CODEC_ID_AAC
    };
    params
        .with_sample_rate(track.sample_rate)
        .with_extra_data(config.clone().into_boxed_slice());

    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(|e| DecodeError::Failed(e.to_string()))?;

    let mut out: Vec<f32> = Vec::new();
    let mut channels = track.channels;
    let mut rate = track.sample_rate;
    let mut decoded = 0usize;

    let limit = pcm_budget(buffer.len());

    for (s, range) in packets(track, buffer.len()) {
        let packet = PacketRef::new(
            0,
            s.decode_timestamp.into(),
            s.duration.into(),
            &buffer[range],
        );
        let Ok(buf) = decoder.decode_ref(&packet) else {
            continue;
        };
        decoded += 1;
        // The container's declared rate and channel count are a header; the decoder's are what the
        // bitstream actually says. Where they disagree the bitstream wins, because it is what the
        // samples were encoded as — and a device configured from the header would resample or
        // mis-map channels for the whole track.
        rate = buf.spec().rate();
        channels = buf.spec().channels().count() as u16;
        if out.len() + buf.frames() * usize::from(channels) > limit {
            tracing::warn!("audio track cut at {limit} PCM samples");
            break;
        }
        interleave(&buf, &mut out);
    }

    if decoded == 0 {
        return Err(DecodeError::Failed(
            "no packet in the track could be decoded".into(),
        ));
    }

    Ok(Pcm {
        samples: out,
        channels,
        sample_rate: rate,
    })
}

/// Decode a RAW audio stream — `<audio src="episode.mp3">` (tick 362), where there is no MP4
/// container and therefore no [`Track`]: the bytes ARE the stream. symphonia's probe finds the
/// format (MPEG audio today; the same seam serves FLAC/Ogg when their features turn on), its
/// packet loop replaces re_mp4's sample table, and the damaged-packet rule matches
/// [`decode_track`]: drop the frame, keep the stream, fail only if NOTHING decodes.
pub fn decode_audio_stream(bytes: &[u8]) -> Result<Pcm, DecodeError> {
    use symphonia::core::codecs::CodecParameters;
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, TrackType};
    use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
    use symphonia::core::meta::MetadataOptions;

    let mss = MediaSourceStream::new(
        Box::new(std::io::Cursor::new(bytes.to_vec())),
        MediaSourceStreamOptions::default(),
    );
    let mut reader = symphonia::default::get_probe()
        .probe(
            &Hint::new(),
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| DecodeError::Unsupported(format!("unprobeable stream: {e}")))?;

    let track = reader
        .default_track(TrackType::Audio)
        .ok_or_else(|| DecodeError::Unsupported("no audio track in stream".into()))?;
    let track_id = track.id;
    let params = match &track.codec_params {
        Some(CodecParameters::Audio(p)) => p.clone(),
        _ => return Err(DecodeError::MissingConfig),
    };
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(|e| DecodeError::Failed(e.to_string()))?;

    let mut out: Vec<f32> = Vec::new();
    let mut channels = 0u16;
    let mut rate = 0u32;
    let mut decoded = 0usize;
    let limit = pcm_budget(bytes.len());
    loop {
        let packet = match reader.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(_) => break, // a truncated tail is a stream that ends, not a failure of what played
        };
        if packet.track_id != track_id {
            continue;
        }
        let Ok(buf) = decoder.decode(&packet) else {
            continue; // the damaged-packet rule — see the doc
        };
        decoded += 1;
        rate = buf.spec().rate();
        channels = buf.spec().channels().count() as u16;
        if out.len() + buf.frames() * usize::from(channels) > limit {
            tracing::warn!("audio stream cut at {limit} PCM samples");
            break;
        }
        interleave(&buf, &mut out);
    }
    if decoded == 0 {
        return Err(DecodeError::Failed(
            "no packet in the stream could be decoded".into(),
        ));
    }
    Ok(Pcm {
        samples: out,
        channels,
        sample_rate: rate,
    })
}

/// Is this an MPEG-audio stream at all? An ID3v2 tag or a raw MPEG sync word — the cheap routing
/// question a fetcher asks before paying for a full probe.
pub fn sniff_mpeg_audio(bytes: &[u8]) -> bool {
    if bytes.len() >= 3 && &bytes[..3] == b"ID3" {
        return true;
    }
    bytes.len() >= 2 && bytes[0] == 0xFF && (bytes[1] & 0xE0) == 0xE0
}

/// Any raw audio stream this crate's probe can plausibly open (tick 364): MPEG audio, FLAC
/// (`fLaC`), or an Ogg container (`OggS` — Vorbis decodes; Opus is a named refusal downstream,
/// which is exactly why the sniff says yes: the probe is the authority, the sniff only routes).
pub fn sniff_audio_stream(bytes: &[u8]) -> bool {
    if sniff_mpeg_audio(bytes) {
        return true;
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        // RIFF alone is not enough — RIFF is also AVI/WebP-RIFF; the WAVE form type decides.
        return true;
    }
    bytes.len() >= 4 && matches!(&bytes[..4], b"fLaC" | b"OggS")
}

/// Append a decoded buffer to the interleaved output, converting to `f32`.
///
/// `GenericAudioBufferRef` is an enum over every sample format symphonia can produce, so the
/// conversion is done through its own `f32` copy rather than by matching each variant here — the
/// variant list is symphonia's to grow, and a match on it would silently drop a new format.
fn interleave(buf: &symphonia::core::audio::GenericAudioBufferRef<'_>, out: &mut Vec<f32>) {
    let frames = buf.frames();
    let channels = buf.spec().channels().count();
    if frames == 0 || channels == 0 {
        return;
    }
    let start = out.len();
    out.resize(start + frames * channels, 0.0);
    buf.copy_to_slice_interleaved(&mut out[start..]);
}
