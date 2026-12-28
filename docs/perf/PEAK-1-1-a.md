# PEAK.1.1.a: cascade CPU, wip/PEAK.1.1 (FastId maps) vs source-matched baseline

Null result. chrome_ver=145.0.7632.116. Host PSI cpu avg60 6-19 during the run (not <5), so the judge is process
user-CPU (`RUSAGE_CHILDREN` delta, preemption wait excluded), 5 paired same-minute runs a side, order flipped each
pair, both binaries built from source with the same release profile (baseline = 488dd58db, new = wip/PEAK.1.1 4194d2f02).
Harness: `scripts/cascade-cpu-paired.py`; raw runs: `docs/perf/peak-1-1-a-paired.json`.

| page | metric | baseline min/med/max | new min/med/max | median below baseline min? |
|---|---|---|---|---|
| puentedemando | user CPU ms | 14069 / 15400 / 18441 | 14717 / 15379 / 20406 | no |
| puentedemando | cascade-stage CPU ms | 12310 / 13430 / 16000 | 12740 / 13260 / 18040 | no |
| World_War_II | user CPU ms | 10757 / 12533 / 13168 | 9185 / 12108 / 12543 | no |
| World_War_II | cascade-stage CPU ms | 9800 / 11350 / 11970 | 7990 / 10870 / 11430 | no |

Bands overlap on both pages in every metric (the gate's red outcome), so no movement is claimed: replacing SipHash
(8.6-13.5% of main-thread samples, <1% after) did not measurably cut cascade CPU. wip/PEAK.1.1 is NOT landed
(no benefit to justify engine churn); the branch is kept. to_computed_style was not touched. Drop the claim.
