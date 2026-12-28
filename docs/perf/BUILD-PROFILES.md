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
  `mimalloc` (shell), **not default**; PEAK.2.a tries to keep the win while cutting the RSS.
- SUCCESS.md contains no numeric binary-size threshold (checked by grep); sizes are reported, none edited.
