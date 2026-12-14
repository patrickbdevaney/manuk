# W7.S6.a.c.a.b — G_H5_FORK red on a clean tree: what it is and where it came from

chrome_ver=145.0.7632.116 (no browser involved; cargo test only)

## Measured on HEAD c92591579 (shared tree: only docs/loop/* modified, engine/ clean)

| run | oracle result |
|---|---|
| `cargo test -p manuk-html5ever --test oracle` (default) | 4 passed, 0 diffs |
| same with `MANUK_H5_LOCAL_CORPUS=1` (9958 local fuzz inputs) | 4 passed; tree-construction 1792/0, tokenizer 34050/0, corpus.pack 9587/0, local 9958/0 |
| oracle with the table-text collapse removed (`(a, b)` instead of `collapse_table_text_errs`) | **FAILED**: `corpus.pack: 73 of 9587 diffs` (fuzz_corpus_matches_upstream) |

So the 73-diff red is reproducible on a clean tree. It is not a local-corpus artefact (it lives in the tracked `engine/html5ever/tests/corpus.pack`).

## What the diff is

Input `corpus.pack[113]` (exact=false, no context): the fork emits exactly one extra line,
`err Unexpected characters in table`, at line 212 of the error list. DOM and every other error line are identical
(`diff` of the two outputs: one `>` line of the error, the rest is test-harness footer).

The oracle collapse added in 0e9781fc8 (W7.H6.1.a.a.a.b) removes runs of that one error in non-exact mode. With it, all 73 inputs compare equal, which is why the gate is green at HEAD. The collapse is a relaxation of the oracle, not a fork fix.

## Mutation: the gate can go red

Worktree at HEAD, tokenizer NUL emit changed to `'X'` (engine/html5ever/src/tokenizer/mod.rs:750):
`tree_construction_dat_matches_upstream FAILED` (24 of 1792 diffs), `tokenizer_inputs_match_upstream FAILED` (12 of 34050), `fuzz_corpus_matches_upstream FAILED` (4585 of 9587). `test result: FAILED. 1 passed; 3 failed`.

## First commit that can carry the divergence

- 5f66cc031 (W7.O1) introduced the in-tree fork (SIMD path removed). Before it there is no fork to diverge.
- Checking out the fork `src/` at 5f66cc031 (against HEAD's oracle without the collapse and HEAD's corpus.pack) reproduces `corpus.pack: 73 of 9587 diffs`. The only fork src difference between 5f66cc031 and HEAD is `util/str.rs`, and the 73 diffs are the same at both.
- So the first bad commit is **5f66cc031**. A plain bisect has no red predicate at HEAD, since the collapse hides the diff there, so this is a bracket from the code, not a bisect.

## Verdict

G_H5_FORK is green on HEAD only because of the table-text collapse in engine/html5ever/tests/oracle.rs (0e9781fc8). The underlying divergence is real and was introduced with the fork (5f66cc031): the removed SIMD path changes the text-chunk boundaries, so the fork reports one more per-chunk "Unexpected characters in table" error on 73 of 9587 corpus inputs. Whether to keep the relaxation or fix the fork's chunking is an owner decision; a follow-up row (W7.S6.a.c.a.b.a) carries the fix attempt with the collapse removed as its gate.
