# Release build profiles: size vs speed (PEAK.2)

Measured 2026-12-27, chrome_ver=145.0.7632.116 (no browser comparison here; pin recorded per rule), host 12c/24t,
`cargo build --release --bin manuk`, local fixtures `demo/www/pages/{bulma,cloudflare,vercel,github}.html`
via `manuk render file://… --gui-path` (no network, deterministic). `scripts/peak2-bench.py` interleaves the
configs (a,b,c,a,b,c,…), 3 runs a side; cells are process user+sys CPU ms, **min-max band**. A delta inside
the band is not a movement.

Configs: (a) `main` as of ca52099e6 (O3 already on css/layout/dom/page/stylo/selectors/cssparser/taffy/paint/
ownjs/png/flate2/tiny-skia); (b) = (a) + O3 on the crates PEAK.1 left at "s": harfrust, skrifa, read-fonts,
swash, html5ever, markup5ever, manuk-html(5ever), manuk-text, hashbrown, rustc-hash, ahash, fnv, smallvec,
servo_arc, string_cache, icu_segmenter, unicode-bidi/segmentation, kurbo, indexmap; (c) = (b) + `--features mimalloc`.

| config | binary bytes | bulma | cloudflare | vercel | github | RSS github |
|---|---|---|---|---|---|---|
| (a) current | 74,267,400 | 6545-6608 | 1899-1922 | 1172-1189 | 2240-2244 | 213 MB |
| (b) per-crate O3 | 74,659,464 (+0.53%) | 6519-6606 (in band) | 1880-1883 (-1%) | 1169-1178 (in band) | 2158-2181 (-3%) | n/m |
| (c) (b)+mimalloc | 74,837,288 (+0.77%) | 6051-6137 (-7%) | 1784-1807 (-6%) | 1000-1008 (-15%) | 2051-2068 (-8%) | 278 MB (+30%) |

Verdict:
- (b) is outside the band on 2 of 4 pages and in band on the other 2, never worse: **adopted** (Cargo.toml). +0.5% bytes.
- (c) is outside the band on all 4 (-6..-15% CPU) but costs **+30% resident memory** (213 -> 278 MB, 2 runs each,
  same on both). Per-tab footprint is a first-class target, so mimalloc ships as the opt-in cargo feature
  `mimalloc` (shell), **not default**; PEAK.2.a tried purge/arena settings and found no config that keeps the win (see below).
- SUCCESS.md contains no numeric binary-size threshold (checked by grep); sizes are reported, none edited.

## PGO (+BOLT) pipeline (PEAK.3)

`scripts/pgo-build.sh` → `target/pgo/manuk`. Own target dirs (`target/pgo-gen`, `target/pgo-use`), so the ordinary
`cargo build --release` is unchanged. Steps: instrumented build (`-Cprofile-generate`), train, `llvm-profdata merge`
(rustup `llvm-tools`, same LLVM as rustc 1.99.1), rebuild with `-Cprofile-use`. Build time on this host ≈ 25 min total.

- **Training corpus** = the 27 `demo/www/pages/*.html` fixtures NOT in the measurement set; **measurement corpus** =
  `bulma cloudflare vercel github` (held out; the script refuses on overlap). The PEAK.1 live-URL corpus is not used
  for training because it needs the network and varies run to run.
- **BOLT: skipped cleanly.** `llvm-bolt` is not installed here (and BOLT sampling needs perf, which is blocked on
  this host class); the script prints the skip and exits 0. Not measured, no claim made.
- **CI**: reproducible on a Linux runner with `rustup component add llvm-tools`; not yet run on CI (no claim).
- Measured with `scripts/pgo-bench.py` (paired, interleaved, 3 a side, per-phase process cpu_ms, min-max; MOVED only if
  bands do not overlap; red control `pgo=/bin/false` prints FAILED), quiet machine, chrome_ver=145.0.7632.116:

| fixture | TOTAL cpu_ms base | TOTAL cpu_ms PGO | first cascade+scripts | other phases |
|---|---|---|---|---|
| bulma | 6380-6500 | 6090-6200 (MOVED, -4%) | 4600-4650 → 4300-4340 | settle_async 730-750 → 630-690 (moved); png_write 240-250 → 290-300 (worse) |
| cloudflare | 1810-1820 | 1600-1630 (MOVED, -11%) | 800-810 → 650-660 | external_stylesheets 330-340 → 260-270; png_write 110-120 → 130-140 (worse) |
| vercel | 1120-1170 | 1070-1070 (MOVED, ~-5%) | 550-600 → 480-500 | png_write 90-100 → 110 (worse) |
| github | 2090-2100 | 1790-1800 (MOVED, -14%) | 1540-1560 → 1290-1300 | external_stylesheets 240 → 200-210 |

  Binary bytes: 74,659,464 (base) → 75,600,584 (PGO, +1.3%). paint_raster is in band on all four.
  `png_write` regresses 20-50 ms (the training pages produce small PNG work relative to cascade) — follow-up PEAK.3.a.
- Output check: rendered PNGs of the PGO and base binaries are byte-identical on github, vercel, cloudflare,
  hackernews, wikipedia; bulma differs run-to-run even base-vs-base (pre-existing nondeterminism, not PGO).
- **Not done**: the full gate wall (`verify.sh`) builds from source via cargo, so it does not exercise
  `target/pgo/manuk`; PGO changes codegen only. No wall-on-PGO-binary claim is made (follow-up PEAK.3.b).

## mimalloc purge/arena settings (PEAK.2.a) — negative result

Measured 2026-12-28, chrome_ver=145.0.7632.116, same fixtures/flow as above, interleaved 3 runs a side, cells are
process CPU ms min-max and peak RSS (ru_maxrss) min-max. Settings are runtime env vars on the (c) binary (no rebuild).
The host was loaded by other jobs (absolute CPU ms ~20% above the PEAK.2 table, wide bands), so only same-run
comparisons count. Red control: a `/bin/false` arm prints FAILED on every fixture.

| config | github CPU | github RSS | vercel RSS | cloudflare RSS | bulma RSS |
|---|---|---|---|---|---|
| (b) no mimalloc | 3220-3407 | 229-230 MB | 313-316 | 232-235 | 408-412 |
| (c) mimalloc default | 2758-2973 (-14%, outside band) | 276-278 (+21%) | 381-400 | 282-288 | 477-489 |
| (c) PURGE_DELAY=0 | 3142-3210 (in band) | 267-271 (+17%) | 352-360 | 253-262 | 436-445 |
| (c) PURGE_DELAY=0 + ARENA_EAGER_COMMIT=0 | 3337-3569 (worse/in band) | 230-232 (+1%) | 315-317 | 237-238 | 399-402 |
| (c) PURGE_DELAY=0 + ARENA_RESERVE=0 | 3333-3509 (in band) | 234-236 (+2%) | 320-322 | 239-241 | 403-405 |

Verdict: **no setting satisfies both halves of the gate.** Every configuration with github RSS within +5% of (b) has
lost the CPU win (github CPU band overlaps (b), bulma/cloudflare no better than (b)); every configuration that keeps
the CPU win leaves RSS +17..+21%. Not adopted: mimalloc stays the opt-in `mimalloc` cargo feature. Not tried: a custom
smaller-arena build of mimalloc (would need patching the dependency, which the constitution forbids).
