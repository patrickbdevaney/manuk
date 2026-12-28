# PEAK.1.3: per-stage subsystem split of script/load CPU

chrome_ver=145.0.7632.116. One sampled run per page (prof build target/prof-cpu/release/manuk, 500 us ptrace sampler, main thread, R-state only), taken at host CPU PSI some avg60=70 and load ~46, so shares are indicative, not a band. No reduction was measured (see GRAPH PEAK.1.3 / PEAK.1.3.a).

## Per-stage subsystem split of main-thread samples (PEAK.1.3)

Sampler windows are the RENDER PHASE stage boundaries (same CLOCK_MONOTONIC for samples and stage lines). Subsystem = leaf-function name match,
so `script engine` is time inside SpiderMonkey/bindings itself and `style`/`layout`/`paint` inside a script stage is engine work the script triggered.

### https://comix.to/

| stage | samples | top subsystems (% of the stage's samples) |
|---|---|---|
| settle_async | 1264 | script engine 91%, memory 6%, other / unattributed 2%, style 1%, html parse/tokenize 0% |
| load_event | 189 | script engine 67%, memory 24%, other / unattributed 9% |

### https://basescan.org/

| stage | samples | top subsystems (% of the stage's samples) |
|---|---|---|
| settle_async | 1430 | script engine 90%, memory 6%, other / unattributed 2%, style 1%, layout 0% |
| load_event | 170 | script engine 69%, memory 22%, other / unattributed 9% |

### https://www.bbc.com/news

| stage | samples | top subsystems (% of the stage's samples) |
|---|---|---|
| settle_async | 4944 | script engine 40%, other / unattributed 28%, memory 18%, style 7%, layout 6% |
| load_event | 2751 | script engine 38%, memory 24%, other / unattributed 20%, style 10%, layout 7% |
| deferred_scripts | 965 | script engine 51%, other / unattributed 29%, memory 15%, style 6%, html parse/tokenize 0% |
| blocking_scripts_and_first_cascade | 491 | memory 32%, other / unattributed 24%, layout 15%, style 15%, script engine 14% |

### https://react.dev/

| stage | samples | top subsystems (% of the stage's samples) |
|---|---|---|
| settle_async | 1768 | other / unattributed 30%, memory 26%, layout 16%, script engine 14%, style 10% |
| blocking_scripts_and_first_cascade | 1682 | style 31%, other / unattributed 30%, memory 28%, layout 5%, script engine 5% |
| deferred_scripts | 1331 | script engine 36%, other / unattributed 29%, memory 17%, style 16%, layout 3% |
| load_event | 171 | script engine 85%, memory 8%, other / unattributed 6%, style 1%, layout 1% |

