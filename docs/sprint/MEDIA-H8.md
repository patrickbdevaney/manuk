# W7.H8 media — what plays, measured

Run: `python3 scripts/media-bench.py` (table in `MEDIA-H8.tsv`, `--selftest` proves the gate goes red).
Path under test is manuk's own demux -> decode -> `AudioClock`/`Transport` -> `frame_at` -> seek, on a
simulated 60 Hz display with +-2.5 ms vsync jitter (3 seeds -> dropped-frame band). `chrome_ver` is recorded
on every row; the bench does not run Chrome.

Shipped decode ladder: AV1 (re_rav1d), H.264 Baseline (OpenH264), AAC/MP3/FLAC/Vorbis-in-Ogg (symphonia).
Measured result: 1 of 7 real-site files plays on the shipped path (the AV1 one); the other 6 are H.264
High/Main or VP8 and have no shipped decoder. A system `ffmpeg` decoder (bench-only, `examples/osdec_bench.rs`)
plays 7/7 with A/V drift <= 10.6 ms and seek error <= 34 ms, so the pipeline (demux, clock, seek) is sound and
the gap is purely a decoder. That decoder was NOT put in shipped code: the SEC.DID.7 exec tripwire (correctly)
refuses a new process spawn that would feed page-supplied bytes to an unsandboxed ffmpeg. Follow-ups W7.H8.e
(sandboxed OS decoder through the confine module + allowlist review) and W7.H8.f (pure-Rust High-profile decode
survey/benchmark) are the route to the >=5 gate.

Honest limits (follow-up rows): eager decode holds RGBA in memory (clips are downscaled to <=640 px and
capped at 192 MB, so the 52 s Sintel trailer plays only its first ~9 s); Opus and WebM-Vorbis audio are
undecodable so those clips play silent; 60 fps content on a jittery 60 Hz display drops frames (band in the
TSV); `canPlayType`/`isTypeSupported` still answer no for the OS-decoded codecs (kept conservative so MSE
players keep their fallback); the bench drives the media crate, the GUI shell link is covered by the
existing shell media gates. No DRM/EME.

## W7.H8.e price (2026-12-09, chrome_ver=145.0.7632.116)
Lever: a confined OS H.264/VP8/VP9 decoder. Priced on the 4 `video` sites of the human corpus (h12-h15), raw HTML fetched
with curl: youtube 0 `<video>` tags in the served HTML, twitch 0, dailymotion 0 (all three build players client-side, MSE);
vimeo 3 `<video>` tags with .mp4/.webm src. So at most 1 of 4 corpus sites (vimeo) could use progressive decode; the rest
need Media Source Extensions, which this lever does not touch. HUMAN-UX `video` row is a code-path check, not a pixel score,
and the HUMAN-SCORECARD video category is 0-0 degraded already. 1 < 3 sites: BLOCKED on price, no confinement code written.
Re-open if MSE (new row) lands, or if the corpus gains progressive-video sites.

## W7.H8.e re-price and landing (2026-12-09, chrome_ver=145.0.7632.116, opus tier)
The first price only looked at the 4 `video`-category sites. `scripts/w7h8e-video-price.py` instead loads **all 52**
corpus pages in pinned headless Chrome (3 runs, `--dump-dom` after a 10 s virtual-time budget) and classifies every
`<video>` by its source. `blob:` means MSE, which this lever cannot help. An http(s) src or `<source>` means progressive,
which this lever moves. Pages with progressive video in 3/3 runs: **h09 theguardian (VP9 webm / HEVC mp4 loops), h13 vimeo
(mp4), h20 amazon (mp4), h35 github (mp4)**, so **4 >= 3 floor**. youtube/twitch/target show `blob:` or no src.
Selftest: a progressive and an MSE fixture classify correctly; `--mutate` (blob rule broken) goes RED. Rows:
`docs/sprint/w7/video-price.tsv`.

Landed: `engine/media/src/osdec.rs` (feature `osdec`, on in the shell) runs the system ffmpeg as a confined child.
`FrameTimeline::decode` falls to it on `Unsupported`. Gate on the shipped path: `scripts/media-bench.py` real-site
**PLAYS 7/7** (1/7 with `MANUK_NO_OS_DECODER=1`) and every fixture plays. Exec tripwire green with the reviewed
SEC.DID.7.d row (RED without it). `tests/osdec_confine.rs`: hostile HLS gets 0 connections under ALL, seccomp-only and
landlock-only, while the unconfined control does connect. Reads outside the tmp dir and file writes are denied (each with
an unconfined control), and the output cap stops an endless stream. Mutation: removing `socket`/`connect` from the
denylist turns `hostile_hls_cannot_open_a_socket` RED on the seccomp-only case.

## W7.H8.f: pure-Rust / permissive decoder survey (2026-12-10, chrome_ver=145.0.7632.116)
Run: `python3 scripts/h8f-decoder-survey.py` (rows in `MEDIA-H8F.tsv`; `--selftest` proves it goes red: a corrupted stream
does not score full, a wrong reference scores 0 bit-exact). Harness: `tools/h8f-bench` (own workspace, not in the shipped
build). Each real file's video track is demuxed to an elementary stream with ffmpeg (bench-only), decoded **in process, no exec**
by each candidate, and EVERY frame compared bit-exact to ffmpeg's I420. "Real files" = the media-bench real set of 7; the
H.264 candidates are scored on its 5 H.264 files, VP8 on its 1 VP8 file; the 2 AV1 files are out of scope (shipped rav1d).
The set has no real VP9 file, so VP9 is scored on the one VP9 fixture only (a weaker claim; the guardian.com VP9 loops from the
H8.e price are not in the bench set). ms/frame is wall time of the whole decode, single run on this machine, default threading
of each crate; the OS column is `ffmpeg -threads 1` wall time per frame of the same stream (includes process start, so it
overstates the OS decoder on short clips; the 1080p-source file is the cleanest comparison).

| candidate | codec | license | declared MSRV (1.88 fit) | real files decoded bit-exact | ms/frame (real, range) | vs `ffmpeg -threads 1` | maintenance (crates.io) |
|---|---|---|---|---|---|---|---|
| rusty_h264-decoder 0.17.4 | H.264 | BSD-2-Clause | 1.85 (fits) | **5/5** (+ High/B-frame fixture) | 0.48-12.63 (12.63 on the 1080p-source file) | 1.3-2.0x slower (1.35 vs 1.05 ms; 12.63 vs 6.64 at the 1080p source) | 23 releases, last 2026-11-23, young (months old), 61k downloads |
| rust_h264 0.6.1 | H.264 | MIT OR Apache-2.0 | **1.89 (does NOT fit 1.88)** | 5/5 | 0.78-24.77 | 2.4-5.4x slower | 7 releases, last 2026-11-03 |
| sillstone-h264 0.4.1 | H.264 "subset" | Apache-2.0 | 1.85 (fits) | **0/5** (errors on CABAC High streams: `mb_qp_delta runaway`, `ref_idx out of list`) | n/a | n/a | 16 releases, last 2026-11-20 |
| vp8-decoder 0.1.3 | VP8 | (MIT OR Apache-2.0) AND BSD-3-Clause | 1.80 (fits) | **1/1** | 2.38 | 1.43x slower (2.38 vs 1.67) | 4 releases, last 2026-11-23, 146k downloads |
| fabric_vp8 0.1.2 | VP8 | MIT OR Apache-2.0 | none declared (unknown) | 1/1 | 7.74 | 4.63x slower | 3 releases, newest 2026-12-08 |
| rusty_vp9 0.3.0 | VP9 | Apache-2.0 | 1.85 (fits) | VP9 fixture 120/120 (no real VP9 file) | 0.41 (fixture, 320x240) | 0.39x of a 1.04 ms figure that is process-start-bound; not comparable | 7 releases, last 2026-11-18 |
| vp9dec 0.2.0 | VP9 | MIT | none declared | fixture 120/120 | 0.54 | same caveat | 4 releases, last 2026-11-28 |
| fabric_vp9 0.1.2 | VP9 | MIT OR Apache-2.0 | none declared | fixture 120/120 | 1.84 | same caveat | 3 releases, newest 2026-12-08 |

Not benchmarked, reason: `h264-decoder` 0.2.5 (xiu) is SPS/PPS parsing only, no pixel decode; `h264r` 0.1.0 (MSRV 1.95, one
release); `hibernia` 0.1.0 (one release, 2026-02); `pith-h264` is a subset decoder like sillstone; `openh264` is C via FFI and
Baseline-only for the shipped path, which is the gap this survey is about; `videoson` is MPL-2.0 and MSRV 1.98.

What this says (measured, not a ship decision):
- Pure-Rust High-profile H.264 exists and works on this set: `rusty_h264-decoder` decodes all 5 real H.264 files (2 CABAC High
  with B-frames among them) bit-exact to ffmpeg, in-process, at 1.3-2.0x ffmpeg's single-thread time. That is the 5/5 the
  sandbox route (W7.H8.e) also reaches, without a child process.
- VP8: `vp8-decoder` is bit-exact on the one real VP8 file at 1.4x ffmpeg-1-thread.
- VP9: three decoders agree bit-exact with ffmpeg on the fixture; **no real-site VP9 file is in the set**, so a real-world VP9
  verdict is open (follow-up W7.H8.f.a).
- Caveats that make this a survey, not an adoption: all candidates are 1-6 months old with few releases; none has been fuzzed
  by us or reviewed for I6 (hostile input: panics, allocation bombs, unsafe). Unsafe-line counts in src (grep, not an audit):
  rusty_h264-decoder 1 (+15 in rusty_h264-common, plus an `accel` crate and `rusty_alloc`/`wide`/`bytemuck`/`libc` deps),
  rust_h264 62, vp8-decoder 47, rusty_vp9 132, vp9dec 167, fabric_vp8/fabric_vp9/sillstone 0/0/22. The repo constitution
  allows sanctioned deps only (I2), so adopting any of these needs a dependency review first. The MSRV column is the declared
  `rust-version`; no 1.88 toolchain is installed here, so a compile on 1.88 was not run.
