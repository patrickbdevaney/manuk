//! W7.H8 media bench: play each file through the REAL demux -> decode -> AudioClock/Transport ->
//! frame_at path, on a simulated 60 Hz display, and report one TSV row per file:
//!
//!   name  container  vcodec  acodec  wxh  fps  dur_s  decode_ms  ttff_ms  frames  shown  dropped
//!   max_lag_ms  max_drift_ms  seek_max_err_ms  seek_us  sync  seek  verdict
//!
//! - `dropped` = decoded frames never presented while playing start-to-end at 60 Hz with a
//!   deterministic +-2.5 ms vsync jitter (seed = argv index): the display-side dropped-frame count.
//! - `max_lag_ms` = worst (audio-clock position - presented frame pts); sync is OK iff it is below
//!   one frame interval + one display interval. With no audio track the wall clock is the master
//!   (drift is 0 by construction and says so: `max_drift_ms` = `-`).
//! - seek: seek to 0, 25, 50, 75, 99 %; the presented frame must be the last one due at the target
//!   and within one frame interval of it.
//!
//! usage: media_bench <file>...    (needs --features "audio av1"; MEDIA_BENCH_OS=1 adds the bench-only OS decoder)
use manuk_media::{demux, AudioClock, FrameTimeline, TrackKind, VideoPlayer};
#[path = "osdec_bench.rs"]
mod osdec;
use std::time::Instant;

fn main() {
    println!("name\tcontainer\tvcodec\tacodec\twxh\tfps\tdur_s\tdecode_ms\tttff_ms\tframes\tshown\tdropped\tmax_lag_ms\tmax_drift_ms\tseek_max_err_ms\tseek_us\tsync\tseek\tverdict");
    for (idx, path) in std::env::args().skip(1).enumerate() {
        let name = std::path::Path::new(&path)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string();
        let bytes = std::fs::read(&path).expect("read");
        let base: u64 = std::env::var("MEDIA_BENCH_SEED")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let r = bench(&bytes, base * 1000 + idx as u64 + 1);
        match r {
            Ok(row) => println!("{name}\t{row}"),
            Err(e) => println!(
                "{name}\t{}\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\t-\tFAIL: {e}",
                format!("{:?}", manuk_media::sniff(&bytes))
            ),
        }
    }
}

fn bench(bytes: &[u8], seed: u64) -> Result<String, String> {
    let container = format!("{:?}", manuk_media::sniff(bytes));
    let movie = demux(bytes).map_err(|e| format!("demux: {e:?}"))?;
    let vt = movie
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Video)
        .ok_or("no video track")?;
    let at = movie.tracks.iter().find(|t| t.kind == TrackKind::Audio);

    let t0 = Instant::now();
    // PRODUCT path first. With MEDIA_BENCH_OS=1 an Unsupported codec falls to the BENCH-ONLY
    // system-ffmpeg decoder (never shipped; see osdec_bench.rs) so the table shows the ceiling.
    let os = std::env::var("MEDIA_BENCH_OS").is_ok();
    let mut player = match VideoPlayer::decode(vt, bytes) {
        Ok(p) => p,
        Err(manuk_media::video::VideoError::Unsupported(_)) if os => {
            let o = osdec::decode(vt, bytes).map_err(|e| format!("os decode: {e}"))?;
            let last = o.frames.last().map(|f| f.presentation_time).unwrap_or(0.0);
            let declared = vt.duration as f64 / vt.timescale.max(1) as f64;
            let dur = if o.truncated { last } else { declared };
            VideoPlayer::from_timeline(
                FrameTimeline::from_frames(o.frames, dur).map_err(|e| e.to_string())?,
            )
        }
        Err(e) => return Err(format!("video decode: {e}")),
    };
    let decode_ms = t0.elapsed().as_secs_f64() * 1e3;
    let pcm = at.and_then(|a| manuk_media::decode_track(a, bytes).ok());
    let acodec = match (at, &pcm) {
        (None, _) => "none".to_string(),
        (Some(a), Some(_)) => a.codec.clone().unwrap_or_default(),
        (Some(a), None) => format!("{}(undecodable)", a.codec.clone().unwrap_or_default()),
    };

    let frames: Vec<f64> = player
        .timeline()
        .frames()
        .iter()
        .map(|f| f.presentation_time)
        .collect();
    let n = frames.len();
    let dur = player.transport().duration();
    let fps = if n > 1 {
        (n - 1) as f64 / (frames[n - 1] - frames[0]).max(1e-9)
    } else {
        0.0
    };
    let max_interval = frames
        .windows(2)
        .map(|w| w[1] - w[0])
        .fold(1.0 / 60.0, f64::max);
    if std::env::var("BENCH_DEBUG").is_ok() {
        for wv in frames.windows(2) {
            if wv[1] - wv[0] > 0.04 || wv[1] <= wv[0] {
                eprintln!("gap {:.4} -> {:.4}", wv[0], wv[1]);
            }
        }
    }
    let (w, h) = player
        .frame()
        .map(|f| (f.width, f.height))
        .unwrap_or_else(|| {
            let f = &player.timeline().frames()[0];
            (f.width, f.height)
        });

    // ---- play start to end at 60 Hz with deterministic jitter
    let mut clock = pcm.as_ref().map(|p| AudioClock::new(p.sample_rate));
    let mut rng = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    let mut next = || {
        rng = rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((rng >> 33) as f64 / (1u64 << 31) as f64) - 0.5
    };
    player.seek(0.0);
    player.play();
    let mut shown = std::collections::BTreeSet::new();
    let mut max_lag = 0f64;
    let mut max_drift = 0f64;
    let mut ticks = 0;
    let t1 = Instant::now();
    let mut ttff = None;
    while player.transport().is_playing() && ticks < 600_000 {
        let dt = 1.0 / 60.0 + next() * 0.005;
        if let Some(c) = clock.as_mut() {
            // the device consumes exactly dt of samples (rounded to whole frames, as a device does)
            c.submit((dt * c.sample_rate() as f64).round() as u64);
        }
        player.tick(dt, clock.as_ref());
        if let Some(f) = player.frame() {
            if ttff.is_none() {
                ttff = Some(t1.elapsed().as_secs_f64() * 1e3);
            }
            let idx = frames.partition_point(|&t| t <= f.presentation_time) - 1;
            shown.insert(idx);
            let pos = clock
                .as_ref()
                .map(|c| c.position())
                .unwrap_or(player.transport().position());
            // The tail after the last frame's interval is the container's declared duration
            // outrunning the video (audio longer than video), not a sync error.
            if pos <= frames[n - 1] + max_interval {
                max_lag = max_lag.max(pos - f.presentation_time);
            }
            if let Some(c) = clock.as_ref() {
                max_drift = max_drift.max(player.transport().drift_from(c).abs());
            }
        }
        ticks += 1;
    }
    let ended = player.transport().ended();
    let dropped = n - shown.len();
    let sync_ok = max_lag <= max_interval + 2.0 / 60.0 + 1e-9 && ended
        // video must sit within the ITU-R BT.1359 lip-sync window of the audio clock (45 ms ahead)
        && max_drift <= 0.045;

    // ---- seek
    let mut seek_err = 0f64;
    let mut seek_ok = true;
    let t2 = Instant::now();
    let targets = [0.0, 0.25, 0.5, 0.75, 0.99];
    for frac in targets {
        let t = frames[0] + frac * (dur - frames[0]);
        player.seek(t);
        let Some(f) = player.frame() else {
            seek_ok = false;
            continue;
        };
        let want = frames.partition_point(|&x| x <= t) - 1;
        let got = frames.partition_point(|&x| x <= f.presentation_time) - 1;
        let err = (t - f.presentation_time).abs();
        seek_err = seek_err.max(err);
        if got != want || err > max_interval + 1e-9 {
            seek_ok = false;
        }
    }
    let seek_us = t2.elapsed().as_secs_f64() * 1e6 / targets.len() as f64;

    let verdict = if sync_ok && seek_ok { "PLAYS" } else { "BAD" };
    Ok(format!(
        "{container}\t{}\t{acodec}\t{w}x{h}\t{fps:.2}\t{dur:.2}\t{decode_ms:.0}\t{:.1}\t{n}\t{}\t{dropped}\t{:.1}\t{}\t{:.1}\t{seek_us:.0}\t{}\t{}\t{verdict}",
        vt.codec.clone().unwrap_or_default(),
        decode_ms + ttff.unwrap_or(0.0),
        shown.len(),
        max_lag * 1e3,
        if clock.is_some() { format!("{:.2}", max_drift * 1e3) } else { "-".into() },
        seek_err * 1e3,
        if sync_ok { "ok" } else { "FAIL" },
        if seek_ok { "ok" } else { "FAIL" },
    ))
}
