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
| media_audio | `media::decode_track` (Opus, Vorbis, AAC): packet mode and demuxed containers, inputs <= 4 KiB, <= 16 packets per track | 622,154 (2026-12-13) | 0 in the 600 s run after the fix | added by W7.WIP.1.a; **finding W7.WIP.1.a.a.c** (Vorbis codeword length), fixed, see below |
| audio_stream | `media::decode_audio_stream` (MP3, FLAC, Ogg, WAV) and the two sniffers | 1,354,555 (2026-12-13) | 0 in the 600 s run after the fix | **finding W7.WIP.1.a.a** (WAV header overflow), fixed, see below |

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

## Raw audio streams (W7.WIP.1.a.a, 2026-12-13, chrome_ver=145.0.7632.116)

- **Finding:** a WAV `fmt ` chunk computes `num_channels * (bits_per_sample / 8)` in u16 before the channel count is
  checked (symphonia-format-riff, `wave/chunks.rs`). Builds with overflow checks (tests, fuzz) panic. The shipped release
  profile has no overflow checks, and the product only feeds a log line, so no effect on a release build is known.
- **Fix:** fork `third_party/symphonia-format-riff` (0.6.1, one `saturating_mul`). The engine lock moved symphonia
  0.6.0 -> 0.6.1, the version the fuzz workspace had already resolved, so shipped and fuzzed decoders now match.
- **Red/green:** `engine/media/tests/hostile_audio.rs` 2 of 5 tests fail with "attempt to multiply with overflow"
  without the fork and pass with it. All 16 crash inputs replay with exit 0 (one site; smallest committed to
  `fuzz-repros/audio_stream/`).
- **Seed size decides what a run finds.** With whole fixtures as seeds (up to 188 KB) 600 s reached 14,239 execs and
  0 crashes. With 4 KiB inputs the same overflow appeared in a 400 s run, and the committed seeds are now 4 KiB heads of
  the fixtures: 1,354,555 execs in 600 s. Limit: streams longer than the seeds' `max_len` (4 KiB) are not fuzzed.

## Container audio tracks at full speed (W7.WIP.1.a.a.c, 2026-12-13, chrome_ver=145.0.7632.116)

- **Why it was slow:** one input could decode up to 128 MiB of PCM (a two-byte Opus packet stands for 120 ms of stereo,
  and the harness could list it thousands of times). `-max_len=4096` alone gave 237 execs/s in a 62 s run.
- **Now:** the harness decodes at most 16 packets of a track, and for Opus at most 60 ms of audio (read from each
  packet's TOC; a longer single packet is still decoded). `scripts/fuzz.sh` passes `-max_len=4096` for this target.
  The two Vorbis seeds were over 4 KiB (the container one was cut before its first cluster) and were regenerated at
  8 kHz mono; all six seeds decode to PCM. The engine's bounds are unchanged.
- **Finding:** a length-ordered Vorbis codebook could assign codeword lengths over 32, and symphonia-codec-vorbis
  0.6.1 indexes a 33-entry table with the length. `decode_track` panicked in debug builds (`len <= 32`) and in release
  builds (index out of bounds). A setup header of about 140 bytes is enough (repro: 150 bytes). The same codec serves
  raw Ogg Vorbis; that path was not reproduced separately.
- **Fix:** fork `third_party/symphonia-codec-vorbis` (0.6.1, one length check that returns a decode error).
- **Red/green:** `engine/media/tests/hostile_audio.rs` (`every_fuzz_repro_is_survived`) fails without the fork in both
  profiles and passes with it.

`FUZZ_RSS_MB=2048 scripts/fuzz.sh 600 media_audio`, in order:

| run | corpus at start | execs | artifacts |
|---|---|---|---|
| bounded harness, unfixed decoder | 1,914 files kept from the old harness | 376,715 (under the 500,000 bar) | 0 |
| bounded harness, unfixed decoder | the 6 committed seeds | 552,204 | 1 (the finding) |
| bounded harness, fixed decoder | the 6 committed seeds | **622,154** | 0 crash, 0 timeout, 0 oom |

Limits: the rate depends on the corpus, as the first row shows. The fuzzer no longer reaches long sample tables, so the
PCM and packet-byte bounds rest on the `hostile_audio.rs` tests. Inputs over 4 KiB are not fuzzed.

## Seeds and the nightly job (W7.S5.e, 2026-12-09)

- **Seed corpora** live in `fuzz/seeds/<target>/` (committed, 41 files, about 200 KB: real HTML/CSS fixtures from
  `tests/fixtures`, generated tiny PNG/JPEG/WebP/GIF/BMP/ICO, a fragmented MP4 and a WebM made with ffmpeg, WebVTT,
  JSON, and hand-written URL/CSP/cookie/JS snippets). `scripts/fuzz.sh` copies them into `fuzz/corpus/<t>` with `cp -n`
  before each run; the corpus itself stays gitignored.
- **Corpus growth** is sampled after every run into `docs/sprint/w7/fuzz-corpus.tsv` (date, target, corpus_files,
  corpus_bytes, seed_files). Smoke check 2026-12-09 (60 s): html_parse 6,463 files from 8 seeds; mcp_json 6,492 from 3.
- **Rows** from `scripts/fuzz.sh` now carry `chrome_ver=$MANUK_CHROME_PIN` instead of `n/a (no browser)`. The nightly
  cron does not export the pin, so its rows read `chrome_ver=unset` until W7.S5.e.b lands.
- **Nightly job:** the existing cron entry `# manuk-fuzz-nightly` (`.git/observer/fuzz-nightly.sh`, 03:15) is the only
  scheduler. Nights so far: 2026-12-01 ran; 2026-12-02..07 left no log line; 2026-12-08 skipped (disk 22 G < 30 G floor);
  2026-12-09 ran (1 h per target).
- **Gate:** `scripts/fuzz-gate.py` (exit 1 when red). GREEN per target = last three nightly rows (seconds 3600) on three
  consecutive dates, execs strictly rising, corpus_files non-decreasing over the same nights. Current state: RED for all
  8 targets (at most two nightly rows, not consecutive). Red-then-green checked on synthetic TSVs: a falling-execs
  mutant, a date gap and a corpus shrink each exit 1; the all-rising case exits 0.
- **html5_fork triage (W7.S5.e.a):** all 11 `crash-*` of 2026-12-09 (04:14-04:18) are **harness artefacts, not fork bugs**.
  Replaying each: DOM dump and quirks mode are byte-identical between the fork and upstream 0.39.0; only the *number of
  repeats* of the parse error `Unexpected characters in table` differs (fork emits 1-5 extra copies, e.g. 3fe92cdb: 29 vs 31
  errors). Cause: the one intentional fork change, removal of the SIMD data-state fast path (W7.O1), changes how the
  tokenizer chunks text runs, and the tree builder emits one such error per text chunk in InTableText. Error multiplicity
  is not spec-defined; the tree and the error sequence are. Verified by diffing the fork's tree_builder against upstream
  (identical modulo rustfmt) and tokenizer (only the SIMD block differs). Fix: the harness collapses consecutive identical
  errors (tree, quirks mode and error sequence stay exact). Repros: `docs/sprint/w7/fuzz-repros/html5_fork/` (11 files),
  replayed by `scripts/fuzz-replay.sh html5_fork`: 0 failing with the fix, 11/11 failing with `FORK_STRICT_ERRORS=1` (so the
  gate can go red). All 1508 artifacts accumulated by 2026-12-11 also pass with the fix (0 tree diffs among them).
  **W7.O1 claim, corrected:** DOM trees are identical on every input tried; parse-error *lists* are byte-identical only
  on the html5lib/corpus inputs of the O1 oracle, and differ in repeat count of one error on table-text inputs under default
  options. Do not cite "errors byte-identical" without that qualifier.

## Nightly triage, 2026-12-10/11 media_demux (W7.S5.t.media_demux.20261211)

201 artifacts (164 crash, 34 timeout, 3 oom), grouped by distinct site. None is a harness artefact. Repros are in
`docs/sprint/w7/fuzz-repros/media_demux/` (smallest artifact per site); `engine/media/tests/hostile.rs` replays them.
Originals are kept, moved to `fuzz/artifacts/media_demux-triaged-1213/`. chrome_ver=145.0.7632.116.

| n | site (upstream) | what a hostile file did | repro | fix |
|---|---|---|---|---|
| 118 | re_mp4 `avc1.rs:206` | `avcC` size smaller than its contents: subtraction underflow | `avc1-avcc-size-underflow` | checked size, then checked against the stream |
| 34 | matroska `lib.rs:1941` `search_seek_head` | leading CRC-32 element re-read forever (hang) | `webm-seekhead-crc32-hang` | seek once, step over the CRC |
| 19 | matroska `lib.rs:1577` | BlockGroup size overflow | `webm-blockgroup-size-overflow` | saturating add |
| 10 | matroska `block.rs:252` | block timestamp `i16::MIN` negation | `webm-block-timestamp-negate` | `unsigned_abs`, saturating add |
| 10 | re_mp4 `meta.rs:177` (allocation) | meta child declares up to 0x4c61766636312e21 bytes: abort or >2 GB RSS | `meta-child-alloc-bomb`, `meta-child-alloc-toobig` | every size/count-driven allocation is checked against the bytes left; 64-bit sizes capped at 2^40 |
| 6 | re_mp4 `meta.rs:177` (underflow) | child size below its header | `meta-child-size-underflow` | box sizes 2..=7 refused at the header; checked subtraction |
| 3 | re_mp4 `reader.rs:176` | empty `stsc`: index out of bounds | `stsc-empty-index` | sample-table indexing returns an error |
| 1 | re_mp4 `mod.rs:340` | `skip_box` offset overflow | `skip-box-size-overflow` | 2^40 size cap |

Found by reading the code next to those sites (no fuzz artifact): a `trun`/`stsz` sample count alone could build a
table of billions of samples (now capped at 2^22 per file, test `a_four_billion_sample_run_is_refused`); a `trun`
with no per-sample fields still looped `sample_count` times (~1.1 s for one box on the alloc-bomb input); a SeekHead
chain that points back at itself looped, and two SeekHead references in one SeekHead panicked.

Both parsers are now forks in `third_party/` (`re_mp4` 0.4.0, `matroska-demuxer` 0.8.1), patched in the root and fuzz
workspaces; changes are marked `manuk (W7.S5.t)` or are the listed saturating/checked arithmetic. The engine had been
locked to `matroska-demuxer` 0.8.0 while the fuzz workspace resolved 0.8.1, so the fuzzer was not testing the shipped
reader; both now resolve the same fork.

Evidence: 201/201 artifacts failed on the pre-fix binary and 0/201 fail after. The 9 repros: all fail pre-fix, all
exit 0 after, peak RSS 34-35 MB (the alloc bomb was 2,126 MB). `FUZZ_RSS_MB=2048 scripts/fuzz.sh 600 media_demux`
on the final code: 4,907,114 execs, 0 crashes, 0 timeouts, 0 OOMs, exit 0 (2026-12-13; an earlier run the same night,
before the empty-`trun` fix: 4,159,521 execs, 0). Mutation check: restoring the CRC-32 re-seek turns `hostile.rs` red
(hang), and lifting the sample cap aborts it on a 3.7 GB allocation.

## Nightly triage, 2026-12-11 css_parse (W7.S5.t.css_parse.20261211)

49 `crash-*` artifacts, one panic site, none a harness artefact: `engine/css/src/lib.rs` `parse_rules_into`, which took
a block at-rule's body as `src[open+1 .. end-1]`. A block never closed (CSS closes it at end of input) has no `}` to
drop. Two repros in `docs/sprint/w7/fuzz-repros/css_parse/`, replayed by `engine/css/tests/hostile.rs`.
chrome_ver=145.0.7632.116.

| n | variant | what a stylesheet did | repro | fix |
|---|---|---|---|---|
| 41 | `byte range starts at N+1 but ends at N` | ends right after an at-rule's `{` | `at-rule-open-brace-at-eof` | `at_block_body`: drop the last byte only if it is `}` |
| 8 | `not a char boundary` | unterminated block ending in a multibyte character | `at-rule-unterminated-multibyte` | same |

The same slice also silently dropped an ASCII last character (`@media screen{p{font-family:red` gave `re`); covered by
`an_unterminated_at_rule_block_keeps_its_last_byte`. Originals moved to `fuzz/artifacts/css_parse-triaged-1213/`.

Evidence: 49/49 failed on the pre-fix binary (built 2026-12-13 02:46), 0/49 and 0/2 repros fail on the fixed one.
`FUZZ_RSS_MB=2048 scripts/fuzz.sh 600 css_parse` on the fixed code: 3,421,038 execs, 0 crashes, exit 0 (2026-12-13).
Mutation check: restoring `end - 1` turns both tests red.

**Found while reading next to the site, not fixed here** (row `W7.S5.t.css_parse.20261211.a`): nothing bounds CSS
nesting depth. `manuk render` segfaults (stack overflow) on 20,000 levels of `@media`, `@layer`, rule nesting,
`@supports (`, `calc(`, `:not(`, `:is(`, `var(`, `[` or a `style=` `calc(`; the `@media` case reached 5.4 GB RSS first.
The fuzzer's inputs are at most 4 KiB, so it cannot find this.

## Deep CSS nesting (W7.S5.t.css_parse.20261211.a)

Stack overflow from nesting depth, on every entry point: stylesheets, `style=`, selectors, `<img sizes>`, and the same
text handed in from script (`querySelector`, `CSS.supports`, `el.style`, `insertRule`). The contents of any `{}`, `()`
or `[]` block past 128 levels are now removed before a parser sees them (`engine/css/src/nesting.rs`, counted with
`cssparser`'s tokenizer), our two brace/paren recursions have their own limit, and Stylo is unmodified.

Evidence, 2026-12-13, chrome_ver=145.0.7632.116: 18 generated 20,000-level pages all ended in signal 11 with the bound
disabled (peak RSS up to 3.9 GB) and all exit 0 with it, `shell/tests/w7s5t_css_nesting.rs` (RSS limit 500 MB). The
release binary also survives the pages built at exactly 128 levels with `ulimit -s 1024`; the debug build needs more
than 2 MB of stack for some of them.

**Still open** (row `W7.S5.t.css_parse.20261211.a.a`): depth that appears only at computed-value time. A chain of custom
properties, each `calc(` x100 around `var()` of the previous one, is within the bound link by link; 40 links (25 KB)
still overflow the stack in `manuk render`, 20 links do not.

**Closed 2026-12-13** (row `W7.S5.t.css_parse.20261211.a.a`): the `var()` reference graph is bounded before the cascade
(`engine/css/src/var_depth.rs`; Stylo unmodified). With the bound disabled the 40-link, 400-link, 100,000-plain-link,
`style=` and across-elements pages all end in signal 11; with it all exit 0 under 500 MB and a 5-link chain still
computes, `shell/tests/w7s5t_css_nesting.rs`, chrome_ver=145.0.7632.116.

## Nightly gate (W7.S5.e)

<!-- nightly:begin -->

Generated by `scripts/fuzz-gate.py --write` from `fuzz-results.tsv` and `fuzz-corpus.tsv`.

| target | gate | nightly rows | last 3 nights (date: execs / corpus files) | reason |
|---|---|---|---|---|
| audio_stream | RED | 0 | - | 0 nightly row(s), need 3 |
| css_parse | RED | 4 | 2026-12-09: 23090687 / ?, 2026-12-10: 20779649 / 7461, 2026-12-11: 21309211 / 7773 | corpus sidecar missing a night 2026-12-09 |
| html5_fork | RED | 4 | 2026-12-09: 6714492 / ?, 2026-12-10: 1174268 / 6060, 2026-12-11: 1020234 / 6641 | corpus sidecar missing a night 2026-12-09 |
| html_parse | GREEN | 4 | 2026-12-09: 6455703 / 6463, 2026-12-10: 2739998 / 9094, 2026-12-11: 2677484 / 9588 | cumulative execs 6455703<9195701<11873185, corpus 6463->9588 |
| image_decode | RED | 4 | 2026-12-09: 2890442 / ?, 2026-12-10: 2914914 / 3386, 2026-12-11: 1776965 / 3665 | corpus sidecar missing a night 2026-12-09 |
| js_eval | RED | 4 | 2026-12-09: 19464714 / ?, 2026-12-10: 17374100 / 886, 2026-12-11: 18905891 / 895 | corpus sidecar missing a night 2026-12-09 |
| mcp_json | GREEN | 4 | 2026-12-09: 25488337 / 6492, 2026-12-10: 22644606 / 6646, 2026-12-11: 24474479 / 6743 | cumulative execs 25488337<48132943<72607422, corpus 6492->6743 |
| media_audio | RED | 0 | - | 0 nightly row(s), need 3 |
| media_demux | RED | 4 | 2026-12-09: 37511251 / ?, 2026-12-10: 26188734 / 3338, 2026-12-11: 15405372 / 3766 | corpus sidecar missing a night 2026-12-09 |
| url_policy | RED | 4 | 2026-12-09: 29981703 / ?, 2026-12-10: 25097574 / 16007, 2026-12-11: 26111747 / 17633 | corpus sidecar missing a night 2026-12-09 |

<!-- nightly:end -->

## Nightly triage, 2026-12-10/11 html5_fork (W7.S5.t.html5_fork.20261211)

Bucketed by first difference between the fork and upstream 0.39.0 (byte-exact replay), with `scripts/h5fork-bucket.py`.
The directory held 1508 files: 454 dated 2026-12-10, 1043 dated 2026-12-11, and 11 from 2026-12-09 already triaged by
W7.S5.e.a. chrome_ver=145.0.7632.116.

| n | first difference | class |
|---|---|---|
| 1508 | tree, quirks mode and error order identical; the fork repeats `Unexpected characters in table` more often | harness artefact |
| 0 | DOM tree or quirks mode differs | fork bug |
| 0 | error sequence differs, or another error's repeat count differs | fork bug |

- **Why it is not a fork bug:** the fork removed upstream's SIMD data-state fast path (W7.O1), so it cuts text into
  different chunks, and the tree builder reports this error once per chunk. The html5lib oracle
  (`engine/html5ever/tests/oracle.rs`, `collapse_table_text_errs`) already tolerates exactly this.
- **Harness change:** the fuzz target collapsed consecutive repeats of *any* error. It now uses the oracle's named rule,
  so only this message is tolerated.
- **Gate:** `scripts/h5fork-bucket.py <dir>` exits 0 only if the buckets sum to the file count and no file fails as the
  nightly runs it. Red check on 60 of the artifacts with temporary fork mutants: foster parenting switched off gave 28
  untolerated (tree differs); the error text changed gave 60 untolerated (error sequence differs); restored fork, 0.
- **Rerun:** `scripts/fuzz.sh 600 html5_fork`: 188,567 execs, 0 crashes (box was shared with other builds).
- Originals are kept, moved to `fuzz/artifacts/html5_fork-triaged-1213/`; the smallest is added to
  `docs/sprint/w7/fuzz-repros/html5_fork/` (12 files now).


## Size-squared demux work (W7.S5.t.media_demux.20261211.a, 2026-12-13)

Found by reading code, not by an artifact. Generated files, release build, `engine/media/tests/linear.rs`, budget 2 s
per file; chrome_ver=145.0.7632.116. "Before" ran the three tests in parallel, "after" one at a time.

| file | what was quadratic | before | after | fix |
|---|---|---|---|---|
| WebM, 50,000 tracks, 200,000 frames (6.4 MB) | per-frame track searches and a per-track scan of all frames | 40.1 s | 86 ms | track number mapped to an index once |
| MP4, 50,000 traks and 50,000 `traf`s (27.6 MB) | `trak`/`trex` search per `traf`, and `Track::trak()` per track | 8.9 s | 144 ms | stored `trak` index, `trex` map (`third_party/re_mp4`) |
| WebM, one 2 MiB `BlockGroup` frame after a 2 MiB `Void` (4.2 MB) | frame-offset search compared at every start | 45.7 s | 11 ms | `memchr::memmem` |

`FUZZ_RSS_MB=2048 scripts/fuzz.sh 180 media_demux` on the fixed code: 1,223,286 execs, 0 crashes, exit 0.

## Hostile audio packets (W7.WIP.1.a, 2026-12-13)

**Finding, fixed.** `decode_track` had no bound on its output. A two-byte Opus packet stands for 120 ms of stereo, so a
1.6 KB packet-mode input ran the unfixed target into libFuzzer's 20 s timeout (102,400 listed packets, about 4.7 GB of
PCM). A sample table may also list the same bytes any number of times. Found by writing the target and reading the
decoder, not by a fuzz run. Fix (`engine/media/src/audio.rs`): PCM is capped at 256 samples per input byte, between
2^25 (128 MiB) and 2^28 (1 GiB), for tracks and raw streams; the packets of a track may add up to twice its buffer.
The track is cut at the cap (about 46 min of 48 kHz stereo at most).

Gate: `engine/media/tests/hostile_audio.rs`, repro `docs/sprint/w7/fuzz-repros/media_audio/`. With the PCM cap removed,
two tests fail (230,400,000 samples from 40 KB); with the packet-byte budget removed, the third fails (2,000 decodes
of a one-packet buffer); all 3 pass with both. chrome_ver=145.0.7632.116 (no browser driven).

Fuzz: `FUZZ_RSS_MB=2048 scripts/fuzz.sh 600 media_audio` on the fixed code: 40,064 execs, 0 crash, 0 timeout, 0 oom, exit 0 (1,914 corpus files from 6 seeds).

Limits: one 10-minute run from six short seeds (0.3 s of each codec). The raw-stream path (`decode_audio_stream`: MP3,
FLAC, Ogg, WAV) has the same cap but no fuzz target and no hostile test.

### Dependency review (I2): `opus-pure` 0.2.6

| item | finding (source in the cargo registry; crates.io and GitHub read 2026-12-13) |
|---|---|
| what | Pure-Rust Opus codec, BSD-3-Clause, MSRV 1.88, no dependencies, no `build.rs`, no FFI; about 45,000 lines in `src/` |
| lineage | fork of `rusty-opus` 0.9.1, itself a fork of `opus-rs`; a port of libopus (`ATTRIBUTION.md`) |
| unsafe | not `forbid(unsafe_code)`: 77 `unsafe {` blocks, 55 `unsafe fn`, 0 `unsafe impl`, 9 `SAFETY` comments, in CELT and SILK SIMD kernels and their callers, decode paths included |
| maintenance | one owner (`stephenberry`), 4 contributors (30 of 33 commits the owner's); crate first published 2026-08-27, 8 releases, last 2026-11-30; 0 open issues, 7 stars, not archived; none yanked |
| upstream testing | states a corruption sweep and three coverage-guided fuzz targets, which found a decoder panic; not re-run here |
| sanction | not on I2's named list, which is the FFI set; a decoder like `symphonia`, used unpatched |

Verdict: **keep, on watch.** It is the only Opus decoder here and it survived the run above, but it is under four months
old, has one maintainer and has much thinly commented `unsafe` on a path hostile bytes reach. `Cargo.lock` pins 0.2.6;
re-review on a version bump. The download count (948,244) is far out of proportion to 7 stars and was not explained, so
it is not counted as evidence of use.

## audio_stream triage, 2026-12-14 nightly (W7.S5.t.audio_stream.20261214, chrome_ver=145.0.7632.116)

Five artifacts newer than the previous nightly, **one distinct site: a host memory stall, a harness artefact**. No
engine code changed.

| artifact (first 12 hex) | written | input | replay alone, 100 runs, ASan | class |
|---|---|---|---|---|
| slow-unit-6075312db3b8 | 04:29:53 | Ogg-like, 2021 B | 81 ms | stall |
| slow-unit-3a52602ffb91 | 04:30:15 | Ogg-like, 2021 B | 82 ms | stall |
| timeout-7e95a05de3dd | 04:30:48 | Ogg-like, 2021 B | 81 ms | stall |
| slow-unit-6a64567c6b00 | 04:31:32 | MPEG-like, 3493 B | 61 ms | stall |
| timeout-7190eea0fa31 | 04:32:05 | MPEG-like, 3493 B | 58 ms | stall |

- **Cause.** At 04:26:56 `backseat-cap` lowered the fuzz slice's `MemoryHigh` from 28G to 10G while the slice used 22G
  (`~/.local/share/backseat/backseat.log`), and raised it again only at 04:38:38. The kernel throttles a cgroup above
  `MemoryHigh`. All five artifacts fall inside that window.
- **All four concurrent targets stalled together**, so it is not this decoder: exec/s fell from 1,756 to 5-13
  (audio_stream), 4,943 to 30-127 (css_parse), 319 to 2-9 (html5_fork) and 771 to 4-33 (html_parse), then recovered.
  `-timeout=20` is wall-clock, so ordinary units crossed it.
- **Replay.** `scripts/fuzz-replay.sh audio_stream <files>`: all five GREEN, under 1 ms per execution. Repros (one per
  input family): `fuzz-repros/audio_stream-stall/`. Red check: with a 30 s sleep planted in `decode_audio_stream` and the
  target rebuilt, both repros go RED (rc=124 at 20,007 ms); restored and rebuilt, both GREEN.
- **No fix row for the decoder.** The false count itself is follow-up W7.S5.t.audio_stream.20261214.a.
- Originals moved to `fuzz/artifacts/audio_stream-triaged-2026-12-14/`.

## css_parse triage, 2026-12-14 nightly (W7.S5.t.css_parse.20261214, chrome_ver=145.0.7632.116)

Two `timeout-*` files were in `fuzz/artifacts/css_parse`, **one distinct site: host memory throttling, a harness
artefact**. No engine code changed. The second file is from the 2026-12-13 nightly, which was killed (rc=143) before it
wrote a css_parse row, so it had no triage node.

| artifact (first 12 hex) | written | input | replay alone, 100 runs, ASan | class |
|---|---|---|---|---|
| timeout-11a96feffd6c | 2026-12-14 04:31:48 | 264 B | 42 ms | stall |
| timeout-e2dd6e8fab7f | 2026-12-13 04:59:17 | 368 B | 58 ms | stall |

- **Cause.** Both were written while `backseat-cap` had the fuzz slice's `MemoryHigh` lowered to 10G: 12-14 from 04:26:56
  to 04:38:38 (the stall described under 'audio_stream triage' below), 12-13 from 04:58:43 to 04:59:19
  (`~/.local/share/backseat/backseat.log`).
- **12-13 stall in the logs.** At about 04:59 four targets slowed together and recovered in the next report: exec/s
  2623 from 6849 (css_parse), 156 from 334 (html5_fork), 418 from 809 (html_parse), 179 from 425 (image_decode).
- **Replay.** `scripts/fuzz-replay.sh css_parse <files>` on a target built from the current tree: both GREEN. The 100 runs
  are mostly answered by the parser's sheet cache, so the time is not a parse rate. Repros:
  `fuzz-repros/css_parse-stall/`. Red check: with a 30 s sleep planted in `Stylesheet::parse` and the target rebuilt,
  both go RED (rc=124 at 20,007 ms); restored and rebuilt, both GREEN.
- **The 12-14 log also counts `crash: 1`,** with no `crash-*` file. The count appeared between 1749 s and 1809 s of the
  run, the minute in which the journal records an OOM kill inside the fuzz scope (04:26:56). Matching by time only; there
  is no input to replay.
- **No fix row for the parser.** Not counting timeouts that replay clean is row W7.S5.t.audio_stream.20261214.a.
- Originals moved to `fuzz/artifacts/css_parse-triaged-2026-12-14/`.

## html_parse triage, 2026-12-14 nightly (W7.S5.t.html_parse.20261214, chrome_ver=145.0.7632.116)

Six artifacts were in `fuzz/artifacts/html_parse`, **one distinct site: host memory throttling, a harness artefact**. No
engine code changed. Four are from the 12-14 nightly; two are from the 2026-12-13 nightly, which was killed (rc=143)
before it wrote its rows, so it had no triage node.

| artifact (first 12 hex) | written | input | replay alone, 100 runs, ASan | class |
|---|---|---|---|---|
| timeout-004b1096dc9e | 2026-12-13 04:54:54 | 379 B | 224 ms | stall |
| timeout-4db07b9ac506 | 2026-12-13 04:59:17 | 570 B | 127 ms | stall |
| slow-unit-a4626665a96a | 2026-12-14 04:29:35 | 625 B | 151 ms | stall |
| slow-unit-b3742a63cf28 | 2026-12-14 04:30:14 | 351 B | 104 ms | stall |
| timeout-a80e5140dcf2 | 2026-12-14 04:30:42 | 352 B | 111 ms | stall |
| timeout-8f753e0a29b6 | 2026-12-14 04:31:48 | 401 B | 315 ms | stall |

- **Cause.** Each was written while `backseat-cap` had the fuzz slice's `MemoryHigh` lowered to 10G
  (`~/.local/share/backseat/backseat.log`): 12-13 from 04:43:53 to 04:57:06 and from 04:58:43 to 04:59:19, 12-14 from
  04:26:56 to 04:38:38. Matched by time.
- **The target's own log.** 12-14: exec/s 752 at 1860 s, 33 at 2005 s, 4 at 2451 s, 856 at 2514 s. 12-13: 855 at
  2187 s, 212 at 2405 s, 809 at 2472 s.
- **Replay.** `scripts/fuzz-replay.sh html_parse <files>` on a target built from the current tree: all six GREEN. Repros
  (the four `timeout-*`): `fuzz-repros/html_parse-stall/`. Red check: with a 30 s sleep planted in
  `manuk_html::parse_bytes` and the target rebuilt, all four go RED (rc=124 at 20,007 ms); restored and rebuilt, all GREEN.
- **No fix row for the parser.** Not counting timeouts that replay clean is row W7.S5.t.audio_stream.20261214.a.
- Originals moved to `fuzz/artifacts/html_parse-triaged-2026-12-14/`.

## html5_fork triage, 2026-12-14 nightly (W7.S5.t.html5_fork.20261214, chrome_ver=145.0.7632.116)

Seven artifacts were in `fuzz/artifacts/html5_fork`, **one distinct site: host memory throttling, a harness artefact**.
No engine code changed. Five are from the 12-14 nightly; two are from the 2026-12-13 nightly, which was killed (rc=143)
before it wrote its rows, so it had no triage node.

| artifact (first 12 hex) | written | input | replay alone, 100 runs, ASan | class |
|---|---|---|---|---|
| timeout-e827debae74e | 2026-12-13 04:55:02 | 597 B | 282 ms | stall |
| timeout-86ccf2f6a8cb | 2026-12-13 04:59:17 | 1295 B | 411 ms | stall |
| slow-unit-f90ef337fe5d | 2026-12-14 04:29:35 | 1236 B | 267 ms | stall |
| slow-unit-8f45b0dbcb98 | 2026-12-14 04:29:59 | 177 B | 100 ms | stall |
| timeout-60a16fea6833 | 2026-12-14 04:30:29 | 760 B | 330 ms | stall |
| slow-unit-172f9d9e72d6 | 2026-12-14 04:31:32 | 1348 B | 684 ms | stall |
| timeout-5d67854eff60 | 2026-12-14 04:32:05 | 1348 B | 680 ms | stall |

- **Cause.** Each was written while `backseat-cap` had the fuzz slice's `MemoryHigh` lowered to 10G
  (`~/.local/share/backseat/backseat.log`): 12-13 from 04:43:53 to 04:57:06 and from 04:58:43 to 04:59:19, 12-14 from
  04:26:56 to 04:38:38. Matched by time.
- **The target's own log (12-14).** 297-383 exec/s in normal reports, 9 at 2005 s, 2 at 2452 s, 377 at 2516 s. The two
  timeouts were counted between 2005 s and 2516 s.
- **The log also counts `crash: 1`,** with no `crash-*` file. It appeared between 1749 s and 1809 s of the run, the
  minute of the 04:26:56 OOM kill inside the fuzz scope (kernel log). Matching by time only; there is no input to replay.
- **Replay.** `scripts/fuzz-replay.sh html5_fork <files>` on a target built from the current tree: all seven GREEN, also
  with `FORK_STRICT_ERRORS=1`, so none is a fork/upstream divergence. Repros (the four `timeout-*`):
  `fuzz-repros/html5_fork-stall/`. Red check: with a 30 s sleep planted in the fork's `parse_document` and the target
  rebuilt, all four go RED (rc=124 at 20,008 ms); restored and rebuilt, all GREEN. The 12 table-text repros: 0 failing.
- **No fix row for the parser.** Not counting timeouts that replay clean is row W7.S5.t.audio_stream.20261214.a.
- Originals moved to `fuzz/artifacts/html5_fork-triaged-2026-12-14/`.

## css_parse triage, 2026-12-16 nightly (W7.S5.t.css_parse.20261216, chrome_ver=145.0.7632.116)

Nine `crash-*` files (129-307 B, written 03:21-03:43) in `fuzz/artifacts/css_parse`, **one distinct site, a real engine
bug: `supports_condition_matches` (`engine/css/src/lib.rs:4428`) sliced `c[i..]` at every byte offset to look for
`" and "` / `" or "`, which panics ("start byte index N is not a char boundary") when `i` falls inside a multibyte
character.** All nine are `@supports` conditions containing multibyte text (e.g. `U+04CB`); replaying each against the
nightly's target gave the same panic location. Any page whose `@supports` condition held a non-ASCII character aborted the
parse.

- **Fix.** Compare bytes (`b[i..].starts_with(b" and ")`); the separators are ASCII so the split points stay on char boundaries.
- **Repro.** `fuzz-repros/css_parse/supports-condition-multibyte-char-boundary` (the 129 B `crash-f26d15d3...`), replayed by
  `engine/css/tests/hostile.rs`, plus `a_supports_condition_with_multibyte_text_parses`. Red-then-green: before the fix both
  tests panic at lib.rs:4428:24; after, both pass, and all nine original artifacts parse without a panic (one-off replay).
- Originals moved to `fuzz/artifacts/css_parse-triaged-2026-12-16/`.
