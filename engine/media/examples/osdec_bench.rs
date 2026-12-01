//! BENCH-ONLY OS video decode — NOT shipped: the exec tripwire (SEC.DID.7) forbids a process spawn in
//! shipped code without a security review (follow-up W7.H8.e). This measures the ceiling a sandboxed
//! OS decoder would give. The rung for what we do not ship a decoder for (H.264 High/Main,
//! VP8, VP9). Runtime-detected system ffmpeg.
//!
//! ## Why this exists, and what it is not
//!
//! MEDIA.md measured that OpenH264 reads Constrained Baseline only, while the open web serves
//! High. W7.H8 measured the consequence on real sites: 5 of 6 real `<video>` files we fetched
//! were High/Main/VP8 and none played. The constitution forbids *owning* patented codecs; it does
//! not forbid asking the operating system for one it already licenses ("H.264/AAC via the OS").
//! This module is that ask: it hands the container bytes to the system `ffmpeg` executable and
//! reads raw RGBA frames back. If there is no `ffmpeg` on PATH the answer is `Unsupported`, the same
//! honest refusal as before — never a crash, never a fake frame.
//!
//! ## Known limits (each is a follow-up row, not a hidden cost)
//!
//! - Decode is eager like every other [`crate::playback::FrameTimeline`] source, so the whole
//!   clip is held as RGBA. To bound that, frames are downscaled to at most 640 px wide and the
//!   timeline stops at [`MAX_BYTES`]; a clip longer than the budget is *truncated and reported*
//!   (`OsDecoded::truncated`), not silently shortened.
//! - Presentation times come from the demuxed sample table (sorted), matched to ffmpeg's frames
//!   in output order with `-fps_mode passthrough` (no duplicate / dropped frames inserted).

use manuk_media::video::{Frame, VideoError};
use manuk_media::{Track, TrackKind};
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// RGBA budget for one decoded clip.
pub const MAX_BYTES: usize = 192 * 1024 * 1024;
/// Widest picture we keep. Wider sources are downscaled (aspect preserved).
pub const MAX_WIDTH: u32 = 640;

/// Is a system `ffmpeg` present? Probed once.
pub fn available() -> bool {
    static A: OnceLock<bool> = OnceLock::new();
    *A.get_or_init(|| {
        Command::new("ffmpeg")
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
}

pub struct OsDecoded {
    pub frames: Vec<Frame>,
    /// The clip had more frames than [`MAX_BYTES`] allows and the tail was dropped.
    pub truncated: bool,
}

/// Decode `track`'s video out of the whole container `buffer`.
pub fn decode(track: &Track, buffer: &[u8]) -> Result<OsDecoded, VideoError> {
    if track.kind != TrackKind::Video || track.width == 0 || track.height == 0 {
        return Err(VideoError::Unsupported("not a sized video track".into()));
    }
    if !available() {
        return Err(VideoError::Unsupported(format!(
            "no video decoder for {} (no system ffmpeg)",
            track.codec.clone().unwrap_or_else(|| "unknown".into())
        )));
    }
    let w = (track.width.min(MAX_WIDTH)) & !1;
    let h = ((track.height as u64 * w as u64 / track.width as u64) as u32) & !1;
    let (w, h) = (w.max(2), h.max(2));
    let frame_bytes = (w * h * 4) as usize;

    let mut times: Vec<f64> = track
        .samples
        .iter()
        .map(|s| s.presentation_start())
        .collect();
    times.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

    // ffmpeg needs a seekable input for MP4 with a trailing moov.
    let path = std::env::temp_dir().join(format!(
        "manuk-osdec-{}-{:x}.bin",
        std::process::id(),
        buffer.len() ^ (buffer.as_ptr() as usize)
    ));
    std::fs::write(&path, buffer).map_err(|e| VideoError::Failed(e.to_string()))?;
    let child = Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(&path)
        .args([
            "-map",
            "0:v:0",
            "-an",
            "-sn",
            "-fps_mode",
            "passthrough",
            "-vf",
        ])
        .arg(format!("scale={w}:{h}"))
        .args(["-f", "rawvideo", "-pix_fmt", "rgba", "-"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => {
            let _ = std::fs::remove_file(&path);
            return Err(VideoError::Failed(e.to_string()));
        }
    };
    let mut out = child.stdout.take().expect("piped");
    let max_frames = MAX_BYTES / frame_bytes;
    let mut frames = Vec::new();
    let mut truncated = false;
    let mut buf = vec![0u8; frame_bytes];
    while out.read_exact(&mut buf).is_ok() {
        if frames.len() >= max_frames {
            truncated = true;
            break;
        }
        let i = frames.len();
        frames.push(Frame {
            width: w,
            height: h,
            rgba: buf.clone(),
            presentation_time: times.get(i).copied().unwrap_or(i as f64 / 30.0),
        });
    }
    drop(out);
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_file(&path);
    if frames.is_empty() {
        return Err(VideoError::Failed(
            "system decoder produced no frames".into(),
        ));
    }
    Ok(OsDecoded { frames, truncated })
}
