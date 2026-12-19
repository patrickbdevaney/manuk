# FL.A5.a — where the soak's RSS slope lived, and the cut

chrome_ver=145.0.7632.116 (`MANUK_CHROME_PIN`). Raw: `docs/sprint/fl/a5a/` (3 summaries + 3 smaps_by_mapping dumps per arm; `*.strings` = commonest strings in the largest anon mapping).
Tools: `bench/agent-tasks/full-browser/soak.py --smaps-at 100,500,1000` (PSS by mapping, `--only`, `--trim-probe`), `soak_ops.py` (one MCP call mix repeated), `heapwalk.py` (in-use chunk histogram of a glibc arena).

## Attribution chain (each step a measurement)
1. **smaps (300 flows, 50→300):** manuk-mcp is one process. The growth is one contiguous 64 MB-aligned anon mapping (a non-main glibc malloc arena): 6.3 → 20.0 MB RSS. The binary's file mappings, `[heap]`, and the 2 MB JS GC chunks stay flat.
2. **Not freed-but-held:** `malloc_trim(0)` called through gdb at flow 60/120 changed RSS by 0 KB; `malloc_stats()` after 100 vs 300 repeats of G04 (goto+click): arena 1 *in use* 7.36 → 14.27 MB of 7.74 → 15.51 MB system bytes (92 % live).
3. **Not one flow type:** J08, D02, E05, J06 repeated alone leak 4.6, 4.1, 4.6, 2.7 MB per 100 flows.
4. **Not navigation:** `soak_ops.py` navigate x300: +1.5 MB/100 (0.015 MB per nav, matches W7.P1.a.a); navigate+observe 1.9; navigate+extract 1.5. J08 `steps:N`: goto 1.5, +click 3.6, +wait 5.5, +read 5.5. **Each state-changing call adds ~2 MB/100 (about 20 KB).**
5. **What the allocations are:** `heapwalk.py` on G04 goto+click, 100 → 300 repeats: +6,597 chunks of 640 B (4.2 MB of the 7.3 MB delta) — 33 per click. A gdb breakpoint on `malloc(617..632)` with a debuginfo build gives the stack: `BTreeMap<String, serde_json::Value>::clone` called from `manuk_mcp::hub::Entry::clone` (mcp/src/hub.rs:49) — a `LeafNode` of the `args` map of a journal entry.
6. **Holder:** `Hub::call` pushes one `Entry` (tool, args map, hashes) onto `Page.log` for every logged call, and every state-changing call (`act`, `fill_form`, `key`, `upload`, `drag`, a second `navigate`) takes `auto_checkpoint`, which stores `Page.log.clone()` — a **deep** clone of every entry. Sixteen auto-checkpoints are kept, so a session held 16 deep copies of its own journal: each new logged call cost 16 entry clones (~20 KB).

## The cut
`Page.log` and `Ckpt.log` are `Vec<Arc<Entry>>` (mcp/src/hub.rs): a checkpoint now copies 8-byte pointers, not the args maps. No behaviour change: entries are immutable once logged; persistence, replay and restore read through the `Arc`.

## Result (3 x 1,000 flows per arm, 3 parallel runs; both arms are the unstripped debuginfo build so only the source differs)
| arm | RSS slope, MB per 100 flows (3 runs) | RSS flow 1 → 1000 | anon >=1 MB PSS at flows 100 / 500 / 1000 | crashes / hangs | functional pass |
|---|---|---|---|---|---|
| before the cut (reverted-cut control) | 5.098, 5.112, 5.083 | 48.5 → 103 MB | 13-14 / 30-34 / 57-58 MB | 0 / 0 | 60.9 % |
| after the cut | 0.558, 0.551, 0.528 | 48.5 → 58 MB | 9 / 12 / 13-14 MB | 0 / 0 | 60.9 % |

The bands are disjoint (5.08-5.11 vs 0.53-0.56, about 9.5x lower). The reverted-cut control is the binary built from the same tree before the edit (`Vec<Entry>` deep clone): 5.1, i.e. the slope returns.
The 5.04 of FL.A5 is the release build; this table is the debuginfo build (a higher baseline, the same slope).

## What is left (0.55 MB per 100 flows = 5.5 KB per flow)
The journal itself (`Page.log`, one entry per logged call, needed for replay/restore and persisted when `MANUK_ACTLOG_DIR` is set) plus the 0.015 MB per navigation of W7.P1.a.a. Both are unbounded in a very long session; bounding the journal changes what restore can replay, so it is a design decision, not a cut made here (follow-up FL.A5.a.a).
