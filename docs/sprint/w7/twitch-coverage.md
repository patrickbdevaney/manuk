Runs: r1, r2, r3  (spread = (max-min)/median across runs)

| metric | r1 | r2 | r3 | spread |
|---|---|---|---|---|
| wall (s) | 13.4 | 12.1 | 11.5 | 16% |
| user CPU (s) | 9.9 | 8.8 | 8.4 | 17% |
| sys CPU (s) | 0.8 | 0.6 | 0.6 | 25% |
| forced reflows (count) | 77 | 78 | 78 | 1% |
| forced reflow cost (ms) | 342.8 | 313.6 | 302.3 | 13% |
| trace end (s, last event) | 13.0 | 11.8 | 11.2 | 15% |
| requests (count) | 249 | 249 | 249 | 0% |
| duplicate requests (count) | 6 | 6 | 6 | 0% |
| duplicate request time (ms) | 893.6 | 751.9 | 590.0 | 40% |

### Phase ledger (MANUK_NET_TRACE `phase` lines, ms)

(no `phase` trace lines in these runs)
| phase | r1 | r2 | r3 | median | spread |
|---|---|---|---|---|---|

### Span ledger (trace kinds with a duration field, ms; count in brackets)

| span | r1 | r2 | r3 |
|---|---|---|---|
| js_eval | 5519 [8199] | 4923 [8173] | 4655 [8154] |
| dynscript_eval | 1294 [85] | 1195 [85] | 1132 [85] |
| dynscript_wait | 1158 [101] | 1091 [101] | 1055 [101] |
| cascade | 1140 [95] | 1019 [96] | 977 [96] |
| cascade_pass | 950 [86] | 843 [86] | 822 [86] |
| js_script | 783 [123] | 816 [123] | 701 [123] |
| layout_pass | 410 [107] | 381 [108] | 375 [108] |
| layout | 318 [95] | 300 [96] | 294 [96] |

### Duplicate fetches (top 5 URLs by repeat count, run 1)

| repeats | url |
|---|---|
| 3 | OPTIONS https://gql.twitch.tv/gql#origin=twilight |
| 3 | POST https://gql.twitch.tv/gql#origin=twilight |

Unique URLs per run: 242, 242, 242

### Engine JS phases (stderr `phase`, ms)

| js phase | r1 | r2 | r3 |
|---|---|---|---|
| realm.event_loop_install | 40 | 33 | 33 |
| el:event_loop_prelude.js | 23 | 18 | 18 |
| realm.window_prelude | 15 | 16 | 14 |
| prewarm.runtime_new | 10 | 6 | 6 |
| el:collections.js | 4 | 4 | 3 |
| realm.install_inner | 4 | 3 | 3 |
| el:reflect.js | 3 | 3 | 3 |
| el:iframe.js | 2 | 2 | 2 |
| el:mse.js | 1 | 1 | 1 |
| el:range.js | 1 | 1 | 1 |
| el:xpath.js | 1 | 1 | 1 |
| el:mutation.js | 1 | 1 | 1 |
| el:attrs.js | 1 | 1 | 1 |
| prewarm.engine_init | 1 | 1 | 1 |
| el:traversal.js | 1 | 0 | 1 |
| el:animatable.js | 0 | 0 | 0 |
| el:clock_skew.js | 0 | 0 | 0 |
| el:reflect_table.js | 0 | 0 | 0 |
| el:inline_handlers.js | 0 | 0 | 0 |
| el:wire_inline.js | 0 | 0 | 0 |
| el:document_url.js | 0 | 0 | 0 |
| el:doc_proto.js | 0 | 0 | 0 |

### Coverage of the traced window by named spans (union; overlaps counted once)

| run | window (s) | covered (s) | covered | largest uncovered gaps (ms @ t=s) |
|---|---|---|---|---|
| r1 | 12.96 | 11.98 | 92.5% | 174@8.2, 158@0.3, 80@8.9, 64@8.4 |
| r2 | 11.80 | 10.99 | 93.2% | 146@8.2, 135@0.2, 77@8.7, 57@8.5 |
| r3 | 11.17 | 10.34 | 92.6% | 223@7.5, 140@0.2, 47@8.1, 32@7.9 |
