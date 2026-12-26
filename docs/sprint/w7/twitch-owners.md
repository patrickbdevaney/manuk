# twitch event-loop owners (USABLE.0.a.b.b.a.a.a.a)

chrome_ver=145.0.7632.116. Command: `python3 -I scripts/twitch-budget.py --owners <3 runs>`; each run = `MANUK_NET_TRACE=<d>/net.tsv target/release/manuk render https://www.twitch.tv/ ... --gui-path`. Owner = the task's callback source (or script url) / microtask source, from `js_owner` trace lines.

Result: owner-tagged 99.7/100.0/100.0% of event_loop_tick+micro eval time (7.6/4.6/4.9 s; run 1 was slower, host noise); top-10 owners 99.0/98.9/98.9%. Mutation `MANUK_NET_TRACE_NO_OWNER=1`: 0.0% x3, gate RED.

Finding: ~54% of the time is one generic wrapper, a MessageChannel-style scheduler `function(){ if (p1.onmessage) p1.onmessage({data:d}) }` (the real work is inside it, one level down), and ~30% is microtask `function(){0==(6&i3)&&n5()}` (a bundled-React-style flush). Next: name the callback behind these two.

Runs: o1, o2, o3  (spread = (max-min)/median across runs)

| metric | o1 | o2 | o3 | spread |
|---|---|---|---|---|
| wall (s) | 16.1 | 12.1 | 12.3 | 33% |
| user CPU (s) | 11.5 | 8.6 | 8.7 | 34% |
| sys CPU (s) | 0.9 | 0.8 | 0.8 | 21% |
| forced reflows (count) | 77 | 77 | 77 | 0% |
| forced reflow cost (ms) | 304.5 | 292.5 | 337.9 | 15% |
| trace end (s, last event) | 15.7 | 11.7 | 11.9 | 34% |
| requests (count) | 248 | 248 | 249 | 0% |
| duplicate requests (count) | 6 | 6 | 6 | 0% |
| duplicate request time (ms) | 573.9 | 493.1 | 567.6 | 14% |

### Phase ledger (MANUK_NET_TRACE `phase` lines, ms)

(no `phase` trace lines in these runs)
| phase | o1 | o2 | o3 | median | spread |
|---|---|---|---|---|---|

### Span ledger (trace kinds with a duration field, ms; count in brackets)

| span | o1 | o2 | o3 |
|---|---|---|---|
| js_eval | 7974 [11284] | 4971 [11261] | 5240 [11271] |
| js_owner | 7557 [2613] | 4580 [2611] | 4850 [2613] |
| dynscript_eval | 1430 [85] | 1147 [85] | 1139 [85] |
| dynscript_wait | 1029 [101] | 1085 [101] | 1206 [101] |
| cascade | 969 [95] | 949 [95] | 1273 [95] |
| cascade_pass | 817 [86] | 810 [86] | 890 [86] |
| js_script | 697 [123] | 688 [123] | 693 [123] |
| layout_pass | 370 [107] | 374 [107] | 402 [107] |
| layout | 289 [95] | 294 [95] | 313 [95] |

### Duplicate fetches (top 5 URLs by repeat count, run 1)

| repeats | url |
|---|---|
| 3 | OPTIONS https://gql.twitch.tv/gql#origin=twilight |
| 3 | POST https://gql.twitch.tv/gql#origin=twilight |

Unique URLs per run: 241, 241, 242

### Engine JS phases (stderr `phase`, ms)

| js phase | o1 | o2 | o3 |
|---|---|---|---|
| realm.event_loop_install | 35 | 32 | 31 |
| prewarm.runtime_new | 16 | 7 | 25 |
| el:event_loop_prelude.js | 19 | 18 | 17 |
| realm.window_prelude | 17 | 15 | 15 |
| prewarm.engine_init | 6 | 2 | 12 |
| realm.install_inner | 4 | 3 | 4 |
| el:collections.js | 4 | 3 | 3 |
| el:iframe.js | 3 | 2 | 2 |
| el:reflect.js | 3 | 2 | 3 |
| el:mse.js | 1 | 1 | 1 |
| el:range.js | 1 | 1 | 1 |
| el:xpath.js | 1 | 1 | 1 |
| el:mutation.js | 1 | 1 | 1 |
| el:attrs.js | 1 | 1 | 1 |
| el:traversal.js | 0 | 0 | 0 |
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
| o1 | 15.69 | 14.79 | 94.2% | 199@10.2, 139@1.3, 59@10.4, 46@10.9 |
| o2 | 11.69 | 10.82 | 92.5% | 169@7.7, 135@0.2, 108@8.3, 45@7.9 |
| o3 | 11.89 | 11.00 | 92.5% | 198@7.7, 135@0.2, 58@8.2, 48@0.5 |

### Owners of event_loop_tick.js + event_loop_micro.js time (top 10 per run 1; ms)

| ms | share of loop time | owner (kind: callback source) |
|---|---|---|
| 4061 | 53.6% | task: function(){ if (p1.onmessage) p1.onmessage({ data: d }); } |
| 2265 | 29.9% | micro: function(){0==(6&i3)&&n5()} |
| 537 | 7.1% | task: function(){n(),o=null} |
| 310 | 4.1% | task: function(){var d=t();d.P[3]=arguments;for(var s=0;s<arguments.length;s++)d.P[s+4]=arguments[s];return d.P[1]={y:this,P:[0],J:[],W:h,O:f,u:h==null?void 0:h.u},d.P[0]=l,b(d),d.P[2]} |
| 134 | 1.8% | task: function(){ cb({ didTimeout: false, timeRemaining: function(){ return 5; } }); } |
| 89 | 1.2% | task: ()=>{this._DEVTOOL_flagEvents.emit("variantAssigned",{...this._DEVTOOL_observedAssignments})} |
| 40 | 0.5% | micro: function () { var info = idbCall({ op: 'open', db: String(name) }); if (info === null) { req.readyState = 'done'; req.error = idbErr('SecurityError', 'this origin has no storage'); req.__fire(' |
| 27 | 0.4% | task: function () { cb(Date.now()); } |
| 24 | 0.3% | task: function(){var o=i();o&&(r.value=Math.max(o.responseStart-s(),0),r.entries=[o],n(!0),a(function(){(n=u(e,r=c("TTFB",0),V,t.reportAllChanges))(!0)}))} |
| 16 | 0.2% | micro: function () { idbCall({ op: 'deleteDatabase', db: String(name) }); req.readyState = 'done'; req.__fire('success'); } |

o1: loop eval 7578 ms, owner-tagged 7557 ms = 99.7%, 36 distinct owners
o1: top-10 owners cover 99.0% of loop time

o2: loop eval 4580 ms, owner-tagged 4580 ms = 100.0%, 36 distinct owners
o2: top-10 owners cover 98.9% of loop time

o3: loop eval 4851 ms, owner-tagged 4850 ms = 100.0%, 36 distinct owners
o3: top-10 owners cover 98.9% of loop time
