# FL.P1.7.a cold-code ordering of the manuk-mcp link: -1.7 to -2.3 MB file-backed PSS per agent (chrome_ver=145.0.7632.116)

What: `mcp/build.rs` links manuk-mcp with GNU gold and `--section-ordering-file` built from `mcp/link-order.txt`, the 8,522 functions
(6.9 MB of the 27.9 MB text) that one navigate+observe session actually runs, in first-touch order. They end up contiguous, so the
kernel's 64 KB fault-around no longer maps cold neighbours into each agent. (gold puts listed sections last; hot code is at 22-28 MB.)

Gate `bench/conc/fl_p1_7_a_ab.py CONTROL ORDERED 3` (5 agents, /heavy navigated twice + observe, per-agent r-x+r-- PSS, interleaved arms):
- control = same source linked with gold, no ordering file: 5.75 [5.60-5.80] MB vs ordered 3.82 [3.76-3.85] MB; bands disjoint, gap 1.74 MB (PASS, bar 1.0).
- control = previous default (bfd) link: 5.80 [5.74-5.84] vs 3.82 [3.79-3.86]; gap 1.88 MB (PASS).
- Mutant (`--mutate`: the control binary on both arms): 5.76 [5.65-5.81] vs 5.79 [5.75-5.82], gap -0.05: red.
- A hand-built ordered binary (same list) measured 3.44 [3.42-3.46] vs 5.76 [5.72-5.80], gap 2.26; the build.rs one lands at 3.82 (not understood, still PASS).
- Training set = the gate's /heavy twice + /form /p/1 /late /f/rfc /f/w3c /f/mdn, so /heavy is in-sample; other pages' cold paths are not ordered.

Pitfalls found: C1/D1 constructor aliases live in the C2/D2 section; static initialisers in `.text.startup.*`; cargo does not relink when only
the order file's content changes behind an unchanged path (build.rs has rerun-if-changed). The 1.1 MB RELRO anon part of the r--p is not file-backed and unaffected.

Regenerate (after big source changes the symbol set drifts; unlisted symbols simply stay cold):
1. `cargo rustc --release -p manuk-mcp --bin manuk-mcp -- -C strip=none` (unstripped copy; MANUK_NO_LINK_ORDER=1 not needed).
2. `nm -S --defined-only BIN | awk '$3 ~ /^[tTwW]$/ {print $1" "$4}' > syms.txt`.
3. `gcc -O2 -o bench/conc/fl_p1_7a/ptprof bench/conc/fl_p1_7a/ptprof.c`; `python3 -I bench/conc/fl_p1_7a/profile.py BIN syms.txt mcp/link-order.txt` (ptrace int3 at each function entry, first hit recorded).
