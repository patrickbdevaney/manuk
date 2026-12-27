# CPU profile of the engine (PEAK.1)

chrome_ver = 145.0.7632.116 (no Chrome is run here; carried for the row convention).
Tool: `scripts/cpu-profile.sh` (perf is blocked on this host, perf_event_paranoid=4): in-engine `RENDER PHASE` /
`CASCADE PHASES` / `LAYOUT PHASES` lines, /proc per-thread CPU polled every 25 ms, ptrace PC sampler on an
unstripped build for hot functions (main thread only). Live network pages, 3 runs each, run back to back;
every number is a min-max band over the OK runs and **a delta inside the band is not a movement**.

## Is the machine's parallelism used? (computed from these runs)

- Host: 12 cores / 24 threads. Highest cores-busy over any stage >= 100 ms on any page: **1.17** (https://www.puentedemando.com/, `dom_content_loaded`).
- The main thread (`manuk`) owns 98.1-100.0% of the process's CPU time over 39 OK runs; every other thread (tokio workers, JS helpers, watchdog) is the remainder.
- **Stylo's parallel traversal is OFF.** `rayon` is linked (a dependency of `stylo`), but the cascade is manuk's own serial per-element loop (`cascade_one_element` in a `for` over the DOM, `engine/css/src/stylo_engine.rs`), not `style::driver::traverse_dom`; the runs show cascade stages at <= ~1 core and no rayon-named thread with CPU. Thread count (36-54 at peak) is process threads, not busy threads. PEAK.4 owns turning it on.
- Layout (taffy), paint (tiny-skia `Mask`/`premultiply`) and the script engine are single-threaded too.

## Per page: CPU ms by phase (median of OK runs, band in brackets)

| page | ok | wall s | peak threads | cascade (style) | layout | script+other (blocking/deferred/settle/load) | network/prefetch+parse | images/css fetch+decode | paint/raster | startup/fonts |
|---|---|---|---|---|---|---|---|---|---|---|
| comix.to | 3/3 | 1.5 [1.3-1.5] | 36 | 12 (1%) [12-14] | 5 (1%) [5-6] | 813 (91%) [725-845] | 0 (0%) [0-10] | 7 (1%) [0-8] | 30 (3%) [20-30] | 20 (2%) [10-20] |
| client.dkitrxmdwoqruvsi.net | 3/3 | 0.3 [0.2-0.4] | 36 | 4 (3%) [2-4] | 0 (0%) [0-0] | 98 (81%) [97-117] | 0 (0%) [0-0] | 0 (0%) [0-0] | 0 (0%) [0-0] | 20 (17%) [20-20] |
| www.mobile.bg | 3/3 | 11.9 [10.5-12.3] | 48 | 310 (16%) [265-424] | 158 (8%) [138-193] | 1162 (61%) [1017-1313] | 100 (5%) [80-110] | 30 (2%) [30-40] | 130 (7%) [130-170] | 10 (1%) [10-20] |
| mkp.gem.gov.in | 0/3 | - | - | - | - | - | - | - | - | - |
| app.ordertime.com | 3/3 | 2.3 [2.3-2.5] | 39 | 128 (19%) [127-154] | 6 (1%) [6-7] | 493 (71%) [483-537] | 40 (6%) [40-40] | 4 (1%) [2-4] | 10 (1%) [10-20] | 10 (1%) [10-10] |
| www.puentedemando.com | 3/3 | 15.4 [15.1-15.6] | 48 | 6078 (54%) [5868-7286] | 1224 (11%) [1070-1306] | 2667 (24%) [2312-2988] | 50 (0%) [40-50] | 10 (0%) [0-10] | 1270 (11%) [950-1310] | 10 (0%) [10-10] |
| basescan.org | 3/3 | 1.4 [1.3-1.4] | 36 | 11 (1%) [11-11] | 5 (1%) [5-6] | 696 (92%) [676-746] | 0 (0%) [0-0] | 0 (0%) [0-8] | 20 (3%) [20-30] | 10 (1%) [10-10] |
| ebanking.bdm-sa.com | 3/3 | 7.5 [7.1-7.7] | 40 | 96 (18%) [80-146] | 5 (1%) [4-9] | 328 (61%) [309-415] | 50 (9%) [50-60] | 30 (6%) [30-30] | 30 (6%) [20-40] | 10 (2%) [10-20] |
| admin.zoomph.com | 3/3 | 1.4 [1.1-1.9] | 36 | 27 (10%) [20-29] | 2 (1%) [1-2] | 181 (67%) [158-209] | 50 (19%) [40-50] | 0 (0%) [0-0] | 10 (4%) [0-10] | 10 (4%) [10-20] |
| virtual.lapampa.edu.ar | 0/3 | - | - | - | - | - | - | - | - | - |
| en.wikipedia.org/World_War_II | 3/3 | 13.0 [12.9-13.6] | 54 | 6068 (54%) [5897-6300] | 1633 (15%) [1598-2072] | 2744 (24%) [2737-2941] | 140 (1%) [140-160] | 40 (0%) [40-50] | 370 (3%) [360-370] | 10 (0%) [10-20] |
| www.bbc.com | 3/3 | 13.3 [12.8-13.4] | 44 | 497 (7%) [415-533] | 1002 (14%) [994-1110] | 4422 (63%) [4175-5158] | 120 (2%) [110-130] | 794 (11%) [207-828] | 160 (2%) [140-160] | 10 (0%) [10-20] |
| react.dev | 3/3 | 4.7 [4.6-4.9] | 52 | 865 (23%) [850-872] | 774 (21%) [752-793] | 1438 (38%) [1422-1464] | 40 (1%) [30-50] | 10 (0%) [0-10] | 610 (16%) [610-650] | 10 (0%) [10-20] |
| ja.wikipedia.org/%E6%97%A5%E6%9C%AC | 3/3 | 19.3 [18.9-21.8] | 54 | 7501 (45%) [7244-7968] | 3970 (24%) [3716-4045] | 3707 (22%) [3352-4078] | 160 (1%) [150-170] | 325 (2%) [312-337] | 790 (5%) [780-810] | 10 (0%) [10-20] |
| en.wikipedia.org/List_of_countries_by_GDP_(nominal) | 3/3 | 5.9 [5.9-6.3] | 44 | 2173 (47%) [1927-2394] | 598 (13%) [514-617] | 1449 (31%) [1440-1518] | 80 (2%) [70-90] | 20 (0%) [10-20] | 280 (6%) [280-320] | 10 (0%) [10-20] |

## Share of CPU across the OK pages (sum of per-page medians)

| phase | CPU ms | % |
|---|---|---|
| cascade (style) | 23769 | 40.1 |
| script+other (blocking/deferred/settle/load) | 20197 | 34.1 |
| layout | 9384 | 15.8 |
| paint/raster | 3710 | 6.3 |
| images/css fetch+decode | 1270 | 2.1 |
| network/prefetch+parse | 830 | 1.4 |
| startup/fonts | 150 | 0.3 |

## Cores busy per stage (process CPU / wall, all threads; first OK run per page, stages >= 50 ms)

| page | stage | wall ms | cpu ms | cores busy |
|---|---|---|---|---|
| comix.to | prefetch_document | 178 | 10 | 0.06 |
| comix.to | blocking_scripts_and_first_cascade | 82 | 80 | 0.73 |
| comix.to | settle_async | 1003 | 620 | 0.63 |
| comix.to | load_event | 112 | 120 | 0.80 |
| client.dkitrxmdwoqruvsi.net | prefetch_document | 263 | 0 | 0.08 |
| client.dkitrxmdwoqruvsi.net | blocking_scripts_and_first_cascade | 88 | 90 | 0.57 |
| www.mobile.bg | prefetch_document | 2360 | 110 | 0.04 |
| www.mobile.bg | blocking_scripts_and_first_cascade | 261 | 260 | 1.04 |
| www.mobile.bg | deferred_scripts | 134 | 130 | 1.05 |
| www.mobile.bg | dom_content_loaded | 59 | 60 | 0.85 |
| www.mobile.bg | settle_async | 8197 | 1080 | 0.12 |
| www.mobile.bg | background_images | 556 | 20 | 0.05 |
| www.mobile.bg | paint_raster | 131 | 130 | 0.84 |
| www.mobile.bg | png_write | 91 | 80 | 1.21 |
| app.ordertime.com | prefetch_document | 781 | 40 | 0.06 |
| app.ordertime.com | blocking_scripts_and_first_cascade | 220 | 220 | 0.96 |
| app.ordertime.com | settle_async | 1387 | 440 | 0.31 |
| www.puentedemando.com | prefetch_document | 391 | 40 | 0.10 |
| www.puentedemando.com | blocking_scripts_and_first_cascade | 1142 | 1140 | 0.98 |
| www.puentedemando.com | deferred_scripts | 129 | 130 | 1.08 |
| www.puentedemando.com | dom_content_loaded | 102 | 100 | 0.98 |
| www.puentedemando.com | settle_async | 6881 | 3240 | 0.46 |
| www.puentedemando.com | load_event | 5046 | 5040 | 1.00 |
| www.puentedemando.com | paint_raster | 1278 | 1270 | 1.00 |
| www.puentedemando.com | png_write | 308 | 310 | 0.97 |
| basescan.org | prefetch_document | 197 | 0 | 0.05 |
| basescan.org | blocking_scripts_and_first_cascade | 66 | 70 | 0.61 |
| basescan.org | settle_async | 966 | 590 | 0.62 |
| basescan.org | load_event | 86 | 80 | 0.70 |
| ebanking.bdm-sa.com | prefetch_document | 4276 | 50 | 0.01 |
| ebanking.bdm-sa.com | blocking_scripts_and_first_cascade | 308 | 300 | 0.94 |
| ebanking.bdm-sa.com | dom_content_loaded | 101 | 110 | 1.08 |
| ebanking.bdm-sa.com | settle_async | 1818 | 110 | 0.06 |
| ebanking.bdm-sa.com | background_images | 814 | 30 | 0.04 |
| admin.zoomph.com | prefetch_document | 1229 | 50 | 0.04 |
| admin.zoomph.com | blocking_scripts_and_first_cascade | 173 | 170 | 0.87 |
| admin.zoomph.com | settle_async | 459 | 40 | 0.11 |
| en.wikipedia.org | startup_runtime_fonts | 76 | 20 | 0.12 |
| en.wikipedia.org | prefetch_document | 800 | 160 | 0.18 |
| en.wikipedia.org | blocking_scripts_and_first_cascade | 4118 | 3940 | 0.95 |
| en.wikipedia.org | deferred_scripts | 393 | 340 | 0.89 |
| en.wikipedia.org | dom_content_loaded | 67 | 60 | 0.75 |
| en.wikipedia.org | settle_async | 6241 | 5710 | 0.91 |
| en.wikipedia.org | load_event | 65 | 60 | 0.88 |
| en.wikipedia.org | background_images | 338 | 40 | 0.12 |
| en.wikipedia.org | paint_raster | 398 | 360 | 0.87 |
| en.wikipedia.org | png_write | 785 | 770 | 0.97 |
| www.bbc.com | prefetch_document | 1055 | 110 | 0.08 |
| www.bbc.com | blocking_scripts_and_first_cascade | 297 | 300 | 0.91 |
| www.bbc.com | deferred_scripts | 571 | 560 | 1.00 |
| www.bbc.com | settle_async | 8002 | 3700 | 0.46 |
| www.bbc.com | load_event | 582 | 520 | 0.86 |
| www.bbc.com | external_stylesheets | 90 | 90 | 0.89 |
| www.bbc.com | images_fetch_decode_apply | 1712 | 1360 | 0.76 |
| www.bbc.com | paint_raster | 162 | 160 | 1.12 |
| www.bbc.com | png_write | 203 | 200 | 0.89 |
| react.dev | prefetch_document | 483 | 30 | 0.08 |
| react.dev | blocking_scripts_and_first_cascade | 895 | 860 | 0.94 |
| react.dev | deferred_scripts | 676 | 670 | 0.98 |
| react.dev | settle_async | 1537 | 1170 | 0.70 |
| react.dev | load_event | 79 | 80 | 1.02 |
| react.dev | background_images | 115 | 10 | 0.26 |
| react.dev | paint_raster | 618 | 610 | 0.97 |
| react.dev | png_write | 293 | 290 | 1.01 |
| ja.wikipedia.org | prefetch_document | 1057 | 170 | 0.14 |
| ja.wikipedia.org | blocking_scripts_and_first_cascade | 5752 | 5370 | 0.92 |
| ja.wikipedia.org | deferred_scripts | 284 | 270 | 1.07 |
| ja.wikipedia.org | dom_content_loaded | 71 | 70 | 0.82 |
| ja.wikipedia.org | settle_async | 9977 | 8460 | 0.85 |
| ja.wikipedia.org | load_event | 93 | 80 | 1.07 |
| ja.wikipedia.org | images_fetch_decode_apply | 2332 | 500 | 0.18 |
| ja.wikipedia.org | masks | 73 | 10 | 0.28 |
| ja.wikipedia.org | background_images | 90 | 20 | 0.22 |
| ja.wikipedia.org | paint_raster | 804 | 770 | 0.96 |
| ja.wikipedia.org | png_write | 905 | 870 | 0.97 |
| en.wikipedia.org | prefetch_document | 634 | 80 | 0.09 |
| en.wikipedia.org | blocking_scripts_and_first_cascade | 1079 | 1080 | 0.97 |
| en.wikipedia.org | deferred_scripts | 121 | 120 | 0.91 |
| en.wikipedia.org | settle_async | 3093 | 2190 | 0.69 |
| en.wikipedia.org | background_images | 72 | 10 | 0.42 |
| en.wikipedia.org | paint_raster | 318 | 320 | 0.91 |
| en.wikipedia.org | png_write | 424 | 420 | 0.99 |

## CPU by thread name (end of run, median over OK runs, ms)

| page | threads |
|---|---|
| comix.to | `manuk` 870, `tokio-rt-worker` 0, `JS Helper` 0, `manuk-js-watchd` 0 |
| client.dkitrxmdwoqruvsi.net | `manuk` 100, `tokio-rt-worker` 0, `JS Helper` 0, `manuk-js-watchd` 0 |
| www.mobile.bg | `manuk` 1760, `tokio-rt-worker` 0, `manuk-js-watchd` 0 |
| app.ordertime.com | `manuk` 670, `tokio-rt-worker` 0, `manuk-js-watchd` 0 |
| www.puentedemando.com | `manuk` 10820, `tokio-rt-worker` 70 |
| basescan.org | `manuk` 720, `tokio-rt-worker` 0, `JS Helper` 0, `manuk-js-watchd` 0 |
| ebanking.bdm-sa.com | `manuk` 460, `tokio-rt-worker` 0, `manuk-js-watchd` 0, `JS Helper` 0 |
| admin.zoomph.com | `manuk` 250, `tokio-rt-worker` 0, `JS Helper` 0, `manuk-js-watchd` 0 |
| en.wikipedia.org | `manuk` 11190, `manuk-js-watchd` 60, `tokio-rt-worker` 50 |
| www.bbc.com | `manuk` 6780, `tokio-rt-worker` 30 |
| react.dev | `manuk` 3510, `tokio-rt-worker` 10 |
| ja.wikipedia.org | `manuk` 16460, `tokio-rt-worker` 70 |
| en.wikipedia.org | `manuk` 4580, `tokio-rt-worker` 10 |

## Hot functions (main thread, ptrace sampler, one run per page)

### https://comix.to/ (1793 samples)

| main-thread subsystem (function-name match) | % |
|---|---|
| other / unattributed | 60.3 |
| script engine (mozjs/ownjs/dom bindings) | 34.8 |
| layout (taffy/manuk_layout/text shaping) | 1.9 |
| style (stylo/selectors/css) | 1.1 |
| paint/raster (tiny-skia/manuk_paint) | 0.9 |
| memory (alloc/free/memcpy/memset) | 0.6 |
| html parse/tokenize | 0.4 |
| net/tls/crypto | 0.1 |

| % | function |
|---|---|
| 53.9 | `(other: kernel/libc/unmapped)` |
| 3.9 | `js::frontend::TokenStreamSpecific<char16_t, js::frontend::ParserAnyCharsAccess<js::frontend::GeneralParser<js:` |
| 2.8 | `js::InternalCallOrConstruct(JSContext*, JS::CallArgs const&, js::MaybeConstruct, js::CallReason)` |
| 2.3 | `encoding_rs::ascii::unpack_stride` |
| 1.5 | `js::jit::DoCallFallback(JSContext*, js::jit::BaselineFrame*, js::jit::ICFallbackStub*, unsigned int, JS::Value` |
| 1.2 | `EnterJit(JSContext*, js::RunState&, unsigned char*)` |
| 1.0 | `<skrifa::outline::glyf::hint::engine::Engine>::run` |
| 0.9 | `js::jit::JitActivation::~JitActivation()` |
| 0.8 | `js::Interpret(JSContext*, js::RunState&)` |
| 0.7 | `js::jit::JitActivation::JitActivation(JSContext*)` |
| 0.7 | `js::RunScript(JSContext*, js::RunState&)` |
| 0.6 | `js::frontend::TokenStreamSpecific<mozilla::Utf8Unit, js::frontend::ParserAnyCharsAccess<js::frontend::GeneralP` |
| 0.6 | `js::unicode::CountUTF16CodeUnits(mozilla::Utf8Unit const*, mozilla::Utf8Unit const*)` |
| 0.6 | `js::frontend::TokenStreamSpecific<mozilla::Utf8Unit, js::frontend::ParserAnyCharsAccess<js::frontend::GeneralP` |
| 0.6 | `js::frontend::GeneralParser<js::frontend::FullParseHandler, mozilla::Utf8Unit>::assignExpr(js::frontend::InHan` |
| 0.6 | `js::jit::MaybeTransition(JSContext*, js::jit::BaselineFrame*, js::jit::ICFallbackStub*)` |
| 0.4 | `js::frontend::TokenStreamSpecific<mozilla::Utf8Unit, js::frontend::ParserAnyCharsAccess<js::frontend::GeneralP` |
| 0.4 | `js::jit::JitHintsMap::shouldTransitionMegamorphic(JSScript*, js::jit::ICScript*, js::jit::ICFallbackStub*)` |
| 0.4 | `(anonymous namespace)::NameResolver::visit(js::frontend::ParseNode*)` |
| 0.3 | `js::gc::ArenaLists::refillFreeListAndAllocate(js::gc::AllocKind, js::gc::ShouldCheckThresholds, js::gc::StallA` |

### https://www.mobile.bg/ (3872 samples)

| main-thread subsystem (function-name match) | % |
|---|---|
| other / unattributed | 43.2 |
| script engine (mozjs/ownjs/dom bindings) | 20.8 |
| style (stylo/selectors/css) | 16.3 |
| layout (taffy/manuk_layout/text shaping) | 7.6 |
| paint/raster (tiny-skia/manuk_paint) | 5.6 |
| memory (alloc/free/memcpy/memset) | 4.8 |
| html parse/tokenize | 1.4 |
| net/tls/crypto | 0.3 |

| % | function |
|---|---|
| 20.1 | `(other: kernel/libc/unmapped)` |
| 1.8 | `<core::hash::sip::Hasher<core::hash::sip::Sip13Rounds> as core::hash::Hasher>::write` |
| 1.7 | `png::filter::filter_internal` |
| 1.4 | `filter_paeth_fpnge` |
| 1.3 | `<chardetng::LatinCandidate>::feed` |
| 1.2 | `<skrifa::outline::glyf::hint::engine::Engine>::run` |
| 1.1 | `sum_buffer` |
| 1.0 | `js::frontend::TokenStreamSpecific<mozilla::Utf8Unit, js::frontend::ParserAnyCharsAccess<js::frontend::GeneralP` |
| 0.9 | `classify` |
| 0.9 | `js::unicode::CountUTF16CodeUnits(mozilla::Utf8Unit const*, mozilla::Utf8Unit const*)` |
| 0.9 | `serde_json::ser::format_escaped_str::<&mut alloc::vec::Vec<u8>, serde_json::ser::PrettyFormatter>` |
| 0.8 | `<read_fonts::tables::glyf::bytecode::decode::Decoder>::decode` |
| 0.8 | `<std::hash::random::RandomState as core::hash::BuildHasher>::hash_one::<&manuk_dom::NodeId>` |
| 0.7 | `<style::stylist::CascadeData>::add_styles` |
| 0.7 | `<manuk_css::ComputedStyle as core::cmp::PartialEq>::eq` |
| 0.7 | `<chardetng::NonLatinCasedCandidate>::feed` |
| 0.7 | `manuk_css::stylo_engine::finish_passes::{closure#3}` |
| 0.7 | `<manuk_dom::Dom>::flat_descendants` |
| 0.6 | `<style::selector_map::MaybeCaseInsensitiveHashMap<string_cache::atom::Atom<stylo_atoms::AtomStaticSet>, smallv` |
| 0.6 | `manuk_layout::solve_memo::begin` |

### https://app.ordertime.com/ (1599 samples)

| main-thread subsystem (function-name match) | % |
|---|---|
| other / unattributed | 49.7 |
| script engine (mozjs/ownjs/dom bindings) | 25.1 |
| style (stylo/selectors/css) | 17.3 |
| html parse/tokenize | 3.2 |
| layout (taffy/manuk_layout/text shaping) | 1.8 |
| memory (alloc/free/memcpy/memset) | 1.4 |
| paint/raster (tiny-skia/manuk_paint) | 0.9 |
| net/tls/crypto | 0.6 |

| % | function |
|---|---|
| 17.6 | `(other: kernel/libc/unmapped)` |
| 5.9 | `<chardetng::LatinCandidate>::feed` |
| 3.8 | `classify` |
| 3.6 | `<chardetng::NonLatinCasedCandidate>::feed` |
| 3.0 | `encoding_rs::variant::decode_to_utf16_raw_impl` |
| 2.4 | `feed` |
| 1.5 | `<encoding_rs::Decoder>::decode_to_utf16_without_replacement` |
| 1.4 | `<core::hash::sip::Hasher<core::hash::sip::Sip13Rounds> as core::hash::Hasher>::write` |
| 1.3 | `<cssparser::parser::Parser>::next_including_whitespace_and_comments` |
| 1.1 | `js::frontend::TokenStreamSpecific<mozilla::Utf8Unit, js::frontend::ParserAnyCharsAccess<js::frontend::GeneralP` |
| 1.1 | `js::Interpret(JSContext*, js::RunState&)` |
| 1.1 | `cssparser::tokenizer::consume_name` |
| 1.0 | `js::unicode::CountUTF16CodeUnits(mozilla::Utf8Unit const*, mozilla::Utf8Unit const*)` |
| 0.9 | `selectors::parser::parse_selector::<style::selector_parser::SelectorParser, style::servo::selector_parser::Sel` |
| 0.8 | `<chardetng::EncodingDetector>::feed_impl` |
| 0.8 | `<manuk_css::MinimalCascade>::build_index_filtered` |
| 0.8 | `js::frontend::GeneralParser<js::frontend::SyntaxParseHandler, mozilla::Utf8Unit>::assignExpr(js::frontend::InH` |
| 0.7 | `manuk_css::parse_selector` |
| 0.7 | `js::frontend::GeneralParser<js::frontend::FullParseHandler, mozilla::Utf8Unit>::assignExpr(js::frontend::InHan` |
| 0.7 | `<serde_json::read::SliceRead>::skip_to_escape` |

### https://www.puentedemando.com/ (19699 samples)

| main-thread subsystem (function-name match) | % |
|---|---|
| other / unattributed | 42.8 |
| style (stylo/selectors/css) | 35.2 |
| paint/raster (tiny-skia/manuk_paint) | 7.1 |
| layout (taffy/manuk_layout/text shaping) | 6.1 |
| memory (alloc/free/memcpy/memset) | 3.9 |
| script engine (mozjs/ownjs/dom bindings) | 3.6 |
| html parse/tokenize | 0.9 |
| net/tls/crypto | 0.4 |

| % | function |
|---|---|
| 17.3 | `(other: kernel/libc/unmapped)` |
| 4.5 | `manuk_css::stylo_map::to_computed_style` |
| 3.9 | `<core::hash::sip::Hasher<core::hash::sip::Sip13Rounds> as core::hash::Hasher>::write` |
| 3.0 | `premultiply_u8` |
| 3.0 | `manuk_css::stylo_engine::cascade_one_element` |
| 2.8 | `<tiny_skia::mask::Mask>::intersect_path` |
| 2.3 | `manuk_css::compound_matches` |
| 2.3 | `selectors::matching::matches_complex_selector_internal::<manuk_css::stylo_dom::StyloElement>` |
| 1.4 | `<std::hash::random::RandomState as core::hash::BuildHasher>::hash_one::<&str>` |
| 1.3 | `core::slice::sort::unstable::quicksort::quicksort::<u32, <u32 as core::cmp::PartialOrd>::lt>` |
| 1.2 | `<manuk_css::MinimalCascade>::cascade_node_inner::{closure#2}` |
| 0.9 | `png::filter::filter_internal` |
| 0.9 | `filter_paeth_fpnge` |
| 0.9 | `finish<core::hash::sip::Sip13Rounds>` |
| 0.9 | `<std::hash::random::RandomState as core::hash::BuildHasher>::hash_one::<&alloc::sync::Arc<str>>` |
| 0.9 | `u8to64_le` |
| 0.8 | `manuk_css::stylo_engine::cascade_via_stylo_sized` |
| 0.7 | `<style::stylist::CascadeData>::add_styles` |
| 0.6 | `<manuk_css::stylo_dom::StyloElement as selectors::tree::Element>::attr_matches` |
| 0.6 | `<hashbrown::map::HashMap<alloc::sync::Arc<str>, (), std::hash::random::RandomState>>::insert` |

### https://basescan.org/ (1721 samples)

| main-thread subsystem (function-name match) | % |
|---|---|
| other / unattributed | 57.9 |
| script engine (mozjs/ownjs/dom bindings) | 36.7 |
| layout (taffy/manuk_layout/text shaping) | 2.1 |
| style (stylo/selectors/css) | 1.5 |
| paint/raster (tiny-skia/manuk_paint) | 1.0 |
| memory (alloc/free/memcpy/memset) | 0.5 |
| html parse/tokenize | 0.2 |
| net/tls/crypto | 0.1 |

| % | function |
|---|---|
| 50.7 | `(other: kernel/libc/unmapped)` |
| 3.9 | `js::frontend::TokenStreamSpecific<char16_t, js::frontend::ParserAnyCharsAccess<js::frontend::GeneralParser<js:` |
| 2.6 | `encoding_rs::ascii::unpack_stride` |
| 2.0 | `js::InternalCallOrConstruct(JSContext*, JS::CallArgs const&, js::MaybeConstruct, js::CallReason)` |
| 1.6 | `js::jit::DoCallFallback(JSContext*, js::jit::BaselineFrame*, js::jit::ICFallbackStub*, unsigned int, JS::Value` |
| 1.2 | `EnterJit(JSContext*, js::RunState&, unsigned char*)` |
| 1.0 | `js::frontend::TokenStreamSpecific<mozilla::Utf8Unit, js::frontend::ParserAnyCharsAccess<js::frontend::GeneralP` |
| 1.0 | `js::Interpret(JSContext*, js::RunState&)` |
| 0.9 | `<skrifa::outline::glyf::hint::engine::Engine>::run` |
| 0.8 | `js::unicode::CountUTF16CodeUnits(mozilla::Utf8Unit const*, mozilla::Utf8Unit const*)` |
| 0.8 | `js::jit::JitActivation::~JitActivation()` |
| 0.6 | `js::jit::JitActivation::JitActivation(JSContext*)` |
| 0.5 | `js::frontend::GeneralParser<js::frontend::FullParseHandler, mozilla::Utf8Unit>::assignExpr(js::frontend::InHan` |
| 0.5 | `js::frontend::GeneralParser<js::frontend::SyntaxParseHandler, mozilla::Utf8Unit>::assignExpr(js::frontend::InH` |
| 0.4 | `js::gc::ArenaLists::refillFreeListAndAllocate(js::gc::AllocKind, js::gc::ShouldCheckThresholds, js::gc::StallA` |
| 0.4 | `js::jit::JitHintsMap::shouldTransitionMegamorphic(JSScript*, js::jit::ICScript*, js::jit::ICFallbackStub*)` |
| 0.4 | `js::jit::MaybeTransition(JSContext*, js::jit::BaselineFrame*, js::jit::ICFallbackStub*)` |
| 0.3 | `ring_core_0_17_14__bn_mul_mont_nohw` |
| 0.3 | `js::frontend::ParserAtomsTable::internLatin1(js::FrontendContext*, unsigned char const*, unsigned int)` |
| 0.3 | `js::frontend::RewritingParseNodeVisitor<FoldVisitor>::visit(js::frontend::ParseNode*&)` |

### https://en.wikipedia.org/wiki/World_War_II (22659 samples)

| main-thread subsystem (function-name match) | % |
|---|---|
| other / unattributed | 45.4 |
| style (stylo/selectors/css) | 29.8 |
| layout (taffy/manuk_layout/text shaping) | 10.9 |
| memory (alloc/free/memcpy/memset) | 5.6 |
| script engine (mozjs/ownjs/dom bindings) | 4.4 |
| paint/raster (tiny-skia/manuk_paint) | 3.4 |
| html parse/tokenize | 0.5 |
| net/tls/crypto | 0.0 |

| % | function |
|---|---|
| 14.1 | `(other: kernel/libc/unmapped)` |
| 7.2 | `manuk_css::stylo_map::to_computed_style` |
| 4.7 | `<core::hash::sip::Hasher<core::hash::sip::Sip13Rounds> as core::hash::Hasher>::write` |
| 3.2 | `selectors::matching::matches_complex_selector_internal::<manuk_css::stylo_dom::StyloElement>` |
| 2.6 | `<manuk_css::AncBloom>::of_ancestors` |
| 2.1 | `<std::hash::random::RandomState as core::hash::BuildHasher>::hash_one::<&str>` |
| 2.1 | `<manuk_dom::ElementData>::has_class` |
| 1.6 | `<std::hash::random::RandomState as core::hash::BuildHasher>::hash_one::<&alloc::sync::Arc<str>>` |
| 1.5 | `png::filter::filter_internal` |
| 1.5 | `finish<core::hash::sip::Sip13Rounds>` |
| 1.3 | `u8to64_le` |
| 1.3 | `position<u8, core::slice::iter::{impl#17}::next::{closure_env#0}<u8, core::str::IsAsciiWhitespace>>` |
| 1.2 | `manuk_css::stylo_engine::cascade_one_element` |
| 1.2 | `filter_paeth_fpnge` |
| 1.1 | `<hashbrown::map::HashMap<alloc::sync::Arc<str>, (), std::hash::random::RandomState>>::insert` |
| 1.1 | `manuk_layout::solve_memo::begin` |
| 1.0 | `<manuk_css::ComputedStyle as core::clone::Clone>::clone` |
| 1.0 | `<manuk_dom::Dom>::flat_descendants` |
| 1.0 | `<str>::trim_matches::<<char>::is_whitespace>` |
| 0.9 | `manuk_css::stylo_engine::cascade_via_stylo_sized` |

### https://www.bbc.com/news (11845 samples)

| main-thread subsystem (function-name match) | % |
|---|---|
| other / unattributed | 46.3 |
| script engine (mozjs/ownjs/dom bindings) | 27.5 |
| layout (taffy/manuk_layout/text shaping) | 9.7 |
| style (stylo/selectors/css) | 8.8 |
| memory (alloc/free/memcpy/memset) | 5.4 |
| paint/raster (tiny-skia/manuk_paint) | 2.0 |
| html parse/tokenize | 0.3 |
| net/tls/crypto | 0.1 |

| % | function |
|---|---|
| 28.5 | `(other: kernel/libc/unmapped)` |
| 2.7 | `format_escaped_str_contents<&mut alloc::vec::Vec<u8, alloc::alloc::Global>, serde_json::ser::PrettyFormatter>` |
| 2.5 | `encoding_rs::ascii::is_ascii` |
| 1.3 | `<core::hash::sip::Hasher<core::hash::sip::Sip13Rounds> as core::hash::Hasher>::write` |
| 0.9 | `png::filter::filter_internal` |
| 0.8 | `js::Interpret(JSContext*, js::RunState&)` |
| 0.8 | `classify` |
| 0.8 | `manuk_css::compound_matches` |
| 0.7 | `<std::hash::random::RandomState as core::hash::BuildHasher>::hash_one::<&manuk_dom::NodeId>` |
| 0.7 | `<chardetng::LatinCandidate>::feed` |
| 0.7 | `<manuk_css::ComputedStyle as core::clone::Clone>::clone` |
| 0.7 | `filter_paeth_fpnge` |
| 0.6 | `<chardetng::NonLatinCasedCandidate>::feed` |
| 0.6 | `js::unicode::CountUTF16CodeUnits(mozilla::Utf8Unit const*, mozilla::Utf8Unit const*)` |
| 0.6 | `js::frontend::ParserAtomsTable::internLatin1(js::FrontendContext*, unsigned char const*, unsigned int)` |
| 0.5 | `js::gc::ArenaLists::refillFreeListAndAllocate(js::gc::AllocKind, js::gc::ShouldCheckThresholds, js::gc::StallA` |
| 0.5 | `manuk_css::incr::incr_sheet_flags` |
| 0.5 | `<alloc::vec::Vec<u8> as core::iter::traits::collect::Extend<&u8>>::extend::<&[u8]>` |
| 0.4 | `(anonymous namespace)::NameResolver::visit(js::frontend::ParseNode*)` |
| 0.4 | `sum_buffer` |

### https://react.dev/ (6350 samples)

| main-thread subsystem (function-name match) | % |
|---|---|
| other / unattributed | 42.7 |
| style (stylo/selectors/css) | 17.1 |
| script engine (mozjs/ownjs/dom bindings) | 13.2 |
| layout (taffy/manuk_layout/text shaping) | 12.3 |
| paint/raster (tiny-skia/manuk_paint) | 12.0 |
| memory (alloc/free/memcpy/memset) | 2.2 |
| html parse/tokenize | 0.4 |
| net/tls/crypto | 0.1 |

| % | function |
|---|---|
| 20.3 | `(other: kernel/libc/unmapped)` |
| 4.7 | `<tiny_skia::mask::Mask>::intersect_path` |
| 3.2 | `premultiply_u8` |
| 2.8 | `<core::hash::sip::Hasher<core::hash::sip::Sip13Rounds> as core::hash::Hasher>::write` |
| 2.0 | `png::filter::filter_internal` |
| 1.5 | `selectors::matching::matches_complex_selector_internal::<manuk_css::stylo_dom::StyloElement>` |
| 1.4 | `filter_paeth_fpnge` |
| 1.3 | `sum_buffer` |
| 1.1 | `<std::hash::random::RandomState as core::hash::BuildHasher>::hash_one::<&manuk_dom::NodeId>` |
| 1.1 | `taffy::compute::flexbox::compute_flexbox_layout::<manuk_layout::taffy_tree::TaffyDom>` |
| 1.0 | `manuk::cmd_render` |
| 1.0 | `manuk_css::compound_matches` |
| 0.9 | `manuk_css::stylo_map::to_computed_style` |
| 0.9 | `manuk_css::stylo_engine::cascade_one_element` |
| 0.9 | `<tiny_skia::pixmap::Pixmap>::fill` |
| 0.8 | `<indexmap::map::IndexMap<string_cache::atom::Atom<stylo_atoms::AtomStaticSet>, core::option::Option<style::pro` |
| 0.8 | `manuk_page::scroll_geometry_of::{closure#0}` |
| 0.6 | `u8to64_le` |
| 0.6 | `core::ptr::drop_glue::<[manuk_layout::LayoutBox]>` |
| 0.6 | `<tiny_skia::color::PremultipliedColorU8>::demultiply` |

### https://ja.wikipedia.org/wiki/%E6%97%A5%E6%9C%AC (27035 samples)

| main-thread subsystem (function-name match) | % |
|---|---|
| other / unattributed | 42.1 |
| style (stylo/selectors/css) | 26.6 |
| layout (taffy/manuk_layout/text shaping) | 13.9 |
| memory (alloc/free/memcpy/memset) | 10.6 |
| script engine (mozjs/ownjs/dom bindings) | 3.1 |
| paint/raster (tiny-skia/manuk_paint) | 3.1 |
| html parse/tokenize | 0.6 |
| net/tls/crypto | 0.0 |

| % | function |
|---|---|
| 13.3 | `(other: kernel/libc/unmapped)` |
| 6.0 | `manuk_css::stylo_map::to_computed_style` |
| 4.8 | `<alloc::vec::Vec<u16>>::extend_with` |
| 4.1 | `<core::hash::sip::Hasher<core::hash::sip::Sip13Rounds> as core::hash::Hasher>::write` |
| 3.8 | `selectors::matching::matches_complex_selector_internal::<manuk_css::stylo_dom::StyloElement>` |
| 3.3 | `<swash::shape::at::CoverageBuilder>::add` |
| 2.2 | `<std::hash::random::RandomState as core::hash::BuildHasher>::hash_one::<&str>` |
| 2.2 | `<manuk_dom::ElementData>::has_class` |
| 2.2 | `<manuk_css::AncBloom>::of_ancestors` |
| 1.7 | `<swash::shape::at::FeatureStoreBuilder>::build_stage` |
| 1.5 | `<std::hash::random::RandomState as core::hash::BuildHasher>::hash_one::<&alloc::sync::Arc<str>>` |
| 1.3 | `png::filter::filter_internal` |
| 1.3 | `filter_paeth_fpnge` |
| 1.2 | `finish<core::hash::sip::Sip13Rounds>` |
| 1.1 | `u8to64_le` |
| 1.0 | `<hashbrown::map::HashMap<alloc::sync::Arc<str>, (), std::hash::random::RandomState>>::insert` |
| 1.0 | `manuk_css::stylo_engine::cascade_one_element` |
| 0.9 | `<manuk_css::ComputedStyle as core::clone::Clone>::clone` |
| 0.9 | `manuk_css::compound_matches` |
| 0.9 | `<manuk_dom::Descendants as core::iter::traits::iterator::Iterator>::next` |

### https://en.wikipedia.org/wiki/List_of_countries_by_GDP_(nominal) (9192 samples)

| main-thread subsystem (function-name match) | % |
|---|---|
| other / unattributed | 42.5 |
| style (stylo/selectors/css) | 28.9 |
| layout (taffy/manuk_layout/text shaping) | 9.4 |
| script engine (mozjs/ownjs/dom bindings) | 7.3 |
| paint/raster (tiny-skia/manuk_paint) | 6.0 |
| memory (alloc/free/memcpy/memset) | 4.9 |
| html parse/tokenize | 0.9 |
| net/tls/crypto | 0.1 |

| % | function |
|---|---|
| 14.6 | `(other: kernel/libc/unmapped)` |
| 6.3 | `manuk_css::stylo_map::to_computed_style` |
| 4.6 | `<core::hash::sip::Hasher<core::hash::sip::Sip13Rounds> as core::hash::Hasher>::write` |
| 2.4 | `png::filter::filter_internal` |
| 2.4 | `selectors::matching::matches_complex_selector_internal::<manuk_css::stylo_dom::StyloElement>` |
| 2.2 | `<std::hash::random::RandomState as core::hash::BuildHasher>::hash_one::<&str>` |
| 2.1 | `<manuk_css::AncBloom>::of_ancestors` |
| 1.6 | `filter_paeth_fpnge` |
| 1.4 | `sum_buffer` |
| 1.3 | `<manuk_css::stylo_dom::StyloElement as selectors::tree::Element>::prev_sibling_element` |
| 1.3 | `<manuk_css::ComputedStyle as core::clone::Clone>::clone` |
| 1.3 | `finish<core::hash::sip::Sip13Rounds>` |
| 1.2 | `manuk_css::stylo_engine::cascade_one_element` |
| 1.1 | `position<u8, core::slice::iter::{impl#17}::next::{closure_env#0}<u8, core::str::IsAsciiWhitespace>>` |
| 1.1 | `u8to64_le` |
| 1.0 | `<std::hash::random::RandomState as core::hash::BuildHasher>::hash_one::<&manuk_dom::NodeId>` |
| 1.0 | `<hashbrown::map::HashMap<alloc::sync::Arc<str>, (), std::hash::random::RandomState>>::insert` |
| 0.9 | `<manuk_dom::ElementData>::has_class` |
| 0.8 | `<std::hash::random::RandomState as core::hash::BuildHasher>::hash_one::<&alloc::sync::Arc<str>>` |
| 0.8 | `<tiny_skia::pixmap::Pixmap>::fill` |

