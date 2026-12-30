# FL.P1.13: free dead copies before the peak (chrome_ver=145.0.7632.116)

At the peak of the `/heavy` trace (1,500-row table, navigate then click) `manuk-mcp` held three snapshot tables
(`HashMap<u64, Entry>`, about 1.3 MB of table each, one being resized) and the pre-act a11y tree, none of them needed by then.

Changes, all in `mcp/src/session.rs` (no engine change):
* the previous snapshot is dropped before the next one is built (act effect, non-diff observe);
* the pre-act tree is dropped after dispatch, `before` after its diff;
* `clickables()` (which builds and frees its own tree) runs before `tree()` holds one;
* a snapshot is one exact-capacity `Vec<(node, Entry)>` instead of an id list plus a map.

`MANUK_MEM_DIET=off` restores all four.

## Gate: `bench/conc/fl_p1_13_ab.py` (run with `python3 -I`, `MANUK_MCP_BIN` = the `-p manuk-mcp` release build)
5 agents alive at once, each running `/heavy`; each process's **Pss** peak sampled at ~1 ms; a cell is the mean of the 5 peaks.
Arms interleaved. PASS iff mean off - mean on >= 3.0 MB, bands disjoint, and the digest of every result text
(form, walk, late, heavy traces plus observe full/diff/interactive; 42 results) is equal.

| MB per agent, mean [min-max] | on | off |
|---|---|---|
| 5 reps (`gate.tsv`) | 35.44 [35.17-35.59] | 38.82 [38.56-39.05] |

Gap 3.38 MB, disjoint, digest equal: PASS. `--mutate` (both arms off): 38.88 vs 38.87, FAIL, exit 1 (`gate-mutant.tsv`).
The untouched pre-change binary (HEAD aa2cb7db6) measures 38.98 [38.77-39.22] with the same script and gives the same digest.
Without the storage change in the off arm the gap was only 1.80 MB (37.27 vs 35.47): about half the saving is the storage.

Unit note: the node's bar is Pss of one agent at N=5. FL.P1.12's numbers are Pss_Anon of a single agent and are not comparable.

## Tests
`cargo test -p manuk-mcp`: two test binaries fail the same way with the switch on and off (`botauth`: the node verifier's
`npm ci` was never run here; `world`: `pq.rs uses TcpStream::connect` outside the fence list) and `isolation` does not
compile (`CookieJar::save_to`). None touches this change (-> FL.P1.13.a).
