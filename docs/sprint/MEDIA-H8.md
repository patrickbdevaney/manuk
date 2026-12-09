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
