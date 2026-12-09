# Security scorecard — continuous fuzzing (W7.S5)

Bar (W7-NORTH-STAR): >=6 fuzz targets running. Harness: `fuzz/` (cargo-fuzz 0.13.2, nightly rustc 1.102, libFuzzer + ASan,
standalone workspace so the main wall never builds it). Runner: `scripts/fuzz.sh [secs] [target...]` (all targets in parallel,
fork mode so a known crash does not starve the run; appends `docs/sprint/w7/fuzz-results.tsv`). Nightly entry:
`0 3 * * * cd manuk && scripts/fuzz.sh 3600`. No browser is driven, so chrome_ver is n/a.

## Targets (all 7 built and ran 600 s, 2026-11-29, no seed corpus)

| target | surface | execs / 600 s | crash artifacts | result |
|---|---|---|---|---|
| html_parse | `parse_bytes`, `parse`, `parse_fragment_in`, `parse_xml` (html5ever/xml5ever -> DOM) | 915,894 | 0 | clean |
| css_parse | `Stylesheet::parse`, color/length/dim/background/content/counter parsers | 1,092,455 | 483 | **finding W7.S5.a** (parse_dim char-boundary panic) |
| url_policy | `is_local_url`, `Preconnector::classify`, `policy::origin`, CSP, Set-Cookie + jar | 478,219 | 592 | **finding W7.S5.b** (is_local_url char-boundary panic) |
| image_decode | `image::load_from_memory` (png/jpeg/gif/webp/bmp/ico, the shipped feature set) | 5,551,222 | 0 | clean |
| mcp_json | `webmcp_tool`, `parse_grants`, `downloads::safe_name/sniff` on arbitrary JSON/bytes | 4,899,441 | 0 | clean |
| media_demux | `media::demux` (mp4/webm/...), `VttTrack::parse` | 6,884,793 | 9 timeouts | **finding W7.S5.c** (demux infinite loop) |
| js_eval | SpiderMonkey FFI: `manuk_js::new_runtime().eval` + `gc` on arbitrary source | 3,992,844 (2026-12-09, after harness fix) | 0 | W7.S5.d resolved: harness artefact, not an engine abort (see below) |

Totals: 7 targets, 21.0 M executions, 4 findings (3 confirmed by a committed minimal repro, 1 awaiting triage).
Repros: `docs/sprint/w7/fuzz-repros/` (replay: `fuzz/target/x86_64-unknown-linux-gnu/release/<target> <file>`; css/url abort, media_demux
spins >60 s, benign HTML input exits 0 on the same binary type).

Limits: no seed corpus, one 10-minute run, so "clean" means no crash in 0.9-5.5 M cold execs, not "safe". LeakSanitizer is
off (SpiderMonkey/singletons leak until exit by design). The page/layout/paint stages and the network stack proper are not
yet targets. Findings W7.S5.a-d and the nightly job W7.S5.e are graph rows.

## Fixes

| finding | fix | evidence |
|---|---|---|
| W7.S5.c media_demux hang | `manuk_media::demux` feeds `re_mp4` through a `BudgetReader` (reads capped at 16x input + 4 KiB; over budget -> `DemuxError::Invalid`). Root cause: every nested container loop in re_mp4 0.4 (`moof`, `traf`, `moov`, `trak`, ...) re-reads a child box declaring size 0..=7 forever. | 63/63 pre-fix timeout inputs (repro + 62 artifacts) exit 0 under `timeout 3` (were 63/63 hung); repro 32 ms; `fuzz.sh 600 media_demux` 2026-12-07: 7,516,026 execs, 0 timeouts; unit test `a_zero_size_nested_box_is_an_error_not_a_hang` red (1 s timeout) with the plain Cursor restored |
| W7.S5.d js_eval empty-input abort | HARNESS ARTEFACT, not an engine bug. The old target kept a `Box<dyn JsRuntime>` in a plain thread-local, so `exit()` dropped it via `__call_tls_dtors`; on a run where no script had executed, mozjs's lazy thread-locals (`trace_traceables`) were already gone and `Runtime::drop` hit `mozalloc_abort`. The shipped `manuk eval ''` drops its runtime as a local and exits 0. Fix: runtime parked in a no-drop-glue TLS, a `Guard` TLS registered after the first eval drops the context then `manuk_js::shutdown()` (the engine's own TeardownGuard ordering). An atexit hook was tried and is too late (mozjs TLS already destroyed). | repro replay: old harness rc=1, fixed rc=0; `fuzz.sh 600 js_eval`: 3,992,844 execs, 0 crashes |
