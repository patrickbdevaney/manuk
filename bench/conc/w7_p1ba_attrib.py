#!/usr/bin/env python3 -I
"""W7.P1.b.a: where a tiny-page navigate call's wall time goes, stage by stage, and the sum check.

R runs x N timed tiny-page navigates (distinct URLs, 5 untimed warm-ups per run) against manuk-mcp --backend engine with
MANUK_PHASE_TIMING on. Per call: client wall ms, and the server's directly-timed stage lines (phase_log) read from stderr.
Disjoint named stages: fetch_join_total, pre_load (drop previous page + GC + malloc_trim), load_async, finish_loading,
service_websockets, settled, nav_fit (cumulative tree+seed+lines+fit), webmcp_poll (= call_total - call_ask: the post-call
tool-list signature round trip). The check, per run, on p50s: |wall - (sum(named) + NOOP_FLOOR)| <= 1 ms, where NOOP_FLOOR is the
bare `unknown tool` round trip (W7.P1.b: 0.08-0.10 ms). Exit 1 on a failed check.
--mutate=<stage> drops that stage from the sum (the red case). usage: w7_p1ba_attrib.py [runs=3] [N=200] [--mutate=stage]
FL.P1.4.a.a: the fetch branch is split into sub-stages (ATTR), each a direct clock: fetch_scratch, fetch_pre_send
(pre-send checks + cookie + redirect joins), fetch_resolve + fetch_tcp (a NEW connection: DNS resolve, then TCP(+TLS); 0 when pooled), fetch_ttfb (request
to response head, connect excluded), fetch_body, fetch_post (head-to-body glue + cache put), fetch_decode, fetch_join_wait (the
join's overhang past the fetch branch). Per call they partition fetch_join_total. The attribution check, on p50s:
|fetch_join_total - sum(ATTR p50)| <= 0.05 ms, else exit 1. --mutate=<stage> drops a stage from that sum too (the red case).
--net-trace also runs manuk-mcp with --no-confine and MANUK_NET_TRACE=<file> and counts the trace's connect/req/body lines.
FL.P1.4.a.a.b: --keepalive is the second arm. The default server answers HTTP/1.0 and closes every response (the pre-registered
arm, unchanged). --keepalive serves HTTP/1.1 persistent connections, so after the first navigate the engine's pooled client reuses
its connection: fetch_resolve + fetch_tcp are 0 on measured navigates. Its rows carry run labels ka-1..ka-R, so the two arms never mix.
Rows (TSV, chrome_ver first) go to stdout."""
import json, os, re, subprocess, sys, tempfile, threading, time, statistics
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
TARGET = os.environ.get("CARGO_TARGET_DIR") or f"{ROOT}/target"
cv = os.environ.get("MANUK_CHROME_PIN")
if not cv: sys.exit("MANUK_CHROME_PIN unset: refusing to emit unpinned rows")
PAGE = b"<!doctype html><title>t</title><body><form><input name=q><button>Go</button></form><p>hello</p>"
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        self.send_response(200); self.send_header("Content-Type", "text/html"); self.send_header("Content-Length", str(len(PAGE))); self.end_headers(); self.wfile.write(PAGE)
# FL.P1.4.a.a.b: the keep-alive arm is the same handler speaking HTTP/1.1 (Content-Length is already sent, so connections persist).
KEEPALIVE = "--keepalive" in sys.argv
class HK(H):
    protocol_version = "HTTP/1.1"
    # Headers and body leave in two small writes; without TCP_NODELAY Nagle holds the body for the client's delayed ACK (~40 ms).
    disable_nagle_algorithm = True
# --mutate-close (red case for the keep-alive gate): label the arm keepalive but serve the close-per-response HTTP/1.0 handler.
CLOSE_MUT = "--mutate-close" in sys.argv
srv = ThreadingHTTPServer(("127.0.0.1", 0), HK if (KEEPALIVE and not CLOSE_MUT) else H); threading.Thread(target=srv.serve_forever, daemon=True).start()
# FL.P1.4.a.a.a: --host=localhost makes hyper run the resolver (an IP literal skips DNS, so resolve is 0 there).
HOST = next((a.split("=", 1)[1] for a in sys.argv[1:] if a.startswith("--host=")), "127.0.0.1")
base = f"http://{HOST}:{srv.server_address[1]}"
pos = [a for a in sys.argv[1:] if not a.startswith("--")]
R = int(pos[0]) if pos else 3; N = int(pos[1]) if len(pos) > 1 else 200
mut = next((a.split("=", 1)[1] for a in sys.argv[1:] if a.startswith("--mutate=")), None)
NOOP_FLOOR = 0.10; TOL = 1.0
ATTR = ["fetch_scratch", "fetch_pre_send", "fetch_resolve", "fetch_tcp", "fetch_ttfb", "fetch_body", "fetch_post", "fetch_decode", "fetch_join_wait"]
ATTR_TOL_MS = 0.05
NET_TRACE = "--net-trace" in sys.argv
# FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a.a.a.a.a.a.a: MANUK_P1BA_PHASE_TIMING=off runs the server WITHOUT MANUK_PHASE_TIMING (the variable is
# removed from the child env, not set to 0: the engine gates on its presence). The stamps then write nothing, so the run reports only the
# client wall (p50/p95 per run and the median of the per-run p50s); no stage gate applies. Default (unset or "on") is the stamped run.
TIMING_OFF = os.environ.get("MANUK_P1BA_PHASE_TIMING", "on") == "off"
if os.environ.get("MANUK_P1BA_PHASE_TIMING", "on") not in ("on", "off"): sys.exit("MANUK_P1BA_PHASE_TIMING must be on|off")
NAMED = ["fetch_join_total", "pre_load", "load_async", "finish_loading", "service_websockets", "settled", "nav_fit", "webmcp_poll"]
def run_once(pin=None, arm_env=None):
    errf = tempfile.NamedTemporaryFile("w+", delete=False)
    # Confinement (landlock) denies a trace file in /tmp, so a traced run passes --no-confine (FL.P1.4.a notes).
    trace = os.path.join(tempfile.mkdtemp(prefix="p1ba-nt-"), "nt.tsv") if NET_TRACE else None
    argv = [os.environ.get("MANUK_MCP_BIN", f"{TARGET}/release/manuk-mcp"), "--backend", "engine", "--agent-profile=full"]
    extra = {"MANUK_NET_TRACE": trace} if trace else {}
    if trace: argv.append("--no-confine")
    if pin: argv = ["taskset", "-c", pin] + argv
    child_env = dict(os.environ, RUST_LOG="off", **extra)
    child_env.pop("MANUK_PREWARM_ALWAYS_GLOBAL", None)
    child_env.update(arm_env or {})
    if TIMING_OFF: child_env.pop("MANUK_PHASE_TIMING", None)
    else: child_env["MANUK_PHASE_TIMING"] = "1"
    p = subprocess.Popen(argv,
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=errf, env=child_env, text=True)
    def w(o):
        p.stdin.write(json.dumps(o) + "\n"); p.stdin.flush()
        while True:
            v = json.loads(p.stdout.readline())
            if v.get("id") == o.get("id"): return v
    w({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "p1ba", "version": "0"}}})
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n"); p.stdin.flush()
    walls = []
    for i in range(N + 5):
        t0 = time.perf_counter()
        r = w({"jsonrpc": "2.0", "id": 10 + i, "method": "tools/call", "params": {"name": "navigate", "arguments": {"url": f"{base}/p{i}"}}})
        walls.append((time.perf_counter() - t0) * 1000)
        assert not r["result"].get("isError"), r
    p.kill(); p.wait(); errf.flush()
    if TIMING_OFF: return walls[5:], [], {}
    calls, cur = [], {}
    for l in open(errf.name):
        m = re.match(r"phase (\S+) ([\d.]+)", l)
        if not m: continue
        k, v = m.group(1), float(m.group(2)); cur[k] = cur.get(k, 0) + v
        if k == "call_total": calls.append(cur); cur = {}
    if len(calls) != N + 5: sys.exit(f"expected {N+5} call_total lines, got {len(calls)}")
    kinds = {}
    if trace:
        for l in open(trace):
            k = l.split("\t", 2)[1] if l.count("\t") >= 1 else "?"
            kinds[k] = kinds.get(k, 0) + 1
    return walls[5:], calls[5:], kinds
med = statistics.median
print("chrome_ver\trun\tstage\tp50_ms")
ok = True
# FL.P1.4.a.a.b.a.a.a.a.a: --pin=<cpulist> (repeatable, needs --keepalive) adds a control arm next to the default keepalive arm: the same server
# under `taskset -c <list>` (every runtime thread shares those CPUs, so a worker wake needs no cross-CPU wake-up). Arms run interleaved; the
# verdict compares ttfb_wake_sched p50 per arm with the unpinned arm and names the arm that removes >= 50%. --mutate-pin runs the
# "pinned" arms unpinned (red case: nothing removes 50%, the verdict FAILs).
PINS = [a.split("=", 1)[1] for a in sys.argv[1:] if a.startswith("--pin=")]
MUTPIN = "--mutate-pin" in sys.argv
# FL.P1.4.a.a.b.a.a.a.a.a (code-level control, after the BLOCKED pin arms): the ~146 us ttfb_wake_sched was traced by the descendant
# nodes to prewarm_js's per-navigate throwaway JS global (not worker park/unpark: the fetch runs on the session current-thread runtime).
# --control-global runs the reference arm "ka" with MANUK_PREWARM_ALWAYS_GLOBAL=1 (the behaviour the 146 us was measured under) next to the
# control arm "skipglobal" (today's default: global skipped after the first per thread), interleaved. --mutate-control runs the control
# arm with the global restored too (red: nothing removes 50%, verdict FAIL). The parent env's MANUK_PREWARM_ALWAYS_GLOBAL is never inherited.
CTRL_GLOBAL = "--control-global" in sys.argv
MUTCTRL = "--mutate-control" in sys.argv
GLOBAL_ON = {"MANUK_PREWARM_ALWAYS_GLOBAL": "1"}
if CTRL_GLOBAL:
    if not KEEPALIVE or PINS: sys.exit("--control-global needs --keepalive and no --pin")
    ARMS = [(None, "ka", GLOBAL_ON), (None, "skipglobal", GLOBAL_ON if MUTCTRL else {})]
else:
    ARMS = ([(None, "ka", {})] + [(None if MUTPIN else p, "pin" + p.replace(",", "_"), {}) for p in PINS]) if PINS else [(None, "ka" if KEEPALIVE else "", {})]
sched_by_arm = {}
wall_off_p50, wall_off_p95 = [], []
for r in range(R):
  for pin, armname, arm_env in ARMS:
    walls, calls, kinds = run_once(pin, arm_env)
    rl = f"{armname}-{r+1}" if armname else str(r+1)
    if TIMING_OFF:
        q = statistics.quantiles(walls, n=20)
        wall_off_p50.append(med(walls)); wall_off_p95.append(q[18])
        print(f"{cv}\t{rl}\tphase_timing_off_client_wall_p50_ms\t{wall_off_p50[-1]:.3f}")
        print(f"{cv}\t{rl}\tphase_timing_off_client_wall_p95_ms\t{wall_off_p95[-1]:.3f}")
        continue
    for c in calls: c["webmcp_poll"] = c["call_total"] - c["call_ask"]
    stages = {k: med(c.get(k, 0.0) for c in calls) for k in NAMED}
    used = [k for k in NAMED if k != mut]
    wall = med(walls); named = sum(stages[k] for k in used)
    per_call = med(abs(w_ - (sum(c.get(k, 0.0) for k in used) + NOOP_FLOOR)) for w_, c in zip(walls, calls))
    sess_other = med(c["call_ask"] - c["b_navigate_total"] - c["settled"] - c["nav_fit"] for c in calls)
    eng_other = med(c["b_navigate_total"] - sum(c.get(k, 0) for k in ("fetch_join_total", "pre_load", "load_async", "finish_loading", "service_websockets")) for c in calls)
    transport = med(w_ - c["call_total"] for w_, c in zip(walls, calls))
    for k in NAMED: print(f"{cv}\t{rl}\t{k}\t{stages[k]:.3f}")
    for k, v in (("session_other(derived)", sess_other), ("engine_other(derived)", eng_other), ("transport_after_call_total(derived)", transport),
                 ("sum_named", named), ("client_wall", wall), ("sum_gap_p50_of_abs_per_call", per_call)):
        print(f"{cv}\t{rl}\t{k}\t{v:.3f}")
    gap = abs(wall - (named + NOOP_FLOOR))
    # Under --net-trace the trace writes sit in the request path, outside every named stage, so this
    # wall-vs-named check is reported as INFO there and does not gate the exit code.
    if NET_TRACE:
        print(f"{cv}\t{rl}\tsum_check_gap\t{gap:.3f}\tINFO(net-trace)")
    else:
        print(f"{cv}\t{rl}\tsum_check_gap\t{gap:.3f}\t{'PASS' if gap <= TOL else 'FAIL'}")
        ok &= gap <= TOL
    # FL.P1.4.a.a attribution table: p50 us per sub-stage, and the sum against fetch_join_total.
    attr_used = [k for k in ATTR if k != mut]
    attr_p50 = {k: med(c.get(k, 0.0) for c in calls) for k in ATTR}
    for k in ATTR: print(f"{cv}\t{rl}\tattr_p50_us:{k}\t{attr_p50[k]*1000:.1f}")
    attr_sum = sum(attr_p50[k] for k in attr_used)
    total_p50 = stages["fetch_join_total"]
    attr_gap = abs(total_p50 - attr_sum)
    resid = med(abs(c["fetch_join_total"] - sum(c.get(k, 0.0) for k in attr_used)) for c in calls)
    print(f"{cv}\t{rl}\tattr_p50_us:fetch_join_total\t{total_p50*1000:.1f}")
    print(f"{cv}\t{rl}\tattr_p50_us:sum_of_stages\t{attr_sum*1000:.1f}")
    print(f"{cv}\t{rl}\tattr_p50_us:sum_gap\t{attr_gap*1000:.1f}\t{'PASS' if attr_gap <= ATTR_TOL_MS else 'FAIL'}")
    print(f"{cv}\t{rl}\tattr_p50_us:per_call_abs_residual_p50\t{resid*1000:.1f}")
    ok &= attr_gap <= ATTR_TOL_MS
    # FL.P1.4.a.a.b.a: fetch_ttfb = ttfb_write + ttfb_server + ttfb_read (IO stamps on the connection); --mutate=<one of them> drops it (red case).
    TT = ["ttfb_write", "ttfb_server", "ttfb_read"]
    tt_p50 = {k: med(c.get(k, 0.0) for c in calls) for k in TT}
    for k in TT: print(f"{cv}\t{rl}\tttfb_p50_us:{k}\t{tt_p50[k]*1000:.1f}")
    tt_sum = sum(tt_p50[k] for k in TT if k != mut)
    tt_gap = abs(attr_p50["fetch_ttfb"] - tt_sum)
    print(f"{cv}\t{rl}\tttfb_p50_us:fetch_ttfb\t{attr_p50['fetch_ttfb']*1000:.1f}")
    print(f"{cv}\t{rl}\tttfb_p50_us:sum_gap\t{tt_gap*1000:.1f}\t{'PASS' if tt_gap <= ATTR_TOL_MS else 'FAIL'}")
    ok &= tt_gap <= ATTR_TOL_MS
    # FL.P1.4.a.a.b.a.a: ttfb_write = ttfb_handoff (request to hyper -> first write) + ttfb_sock (first write -> last); --mutate=<one> drops it (red case).
    WR = ["ttfb_handoff", "ttfb_sock"]
    wr_p50 = {k: med(c.get(k, 0.0) for c in calls) for k in WR}
    for k in WR: print(f"{cv}\t{rl}\tttfbw_p50_us:{k}\t{wr_p50[k]*1000:.1f}")
    wr_gap = abs(tt_p50["ttfb_write"] - sum(wr_p50[k] for k in WR if k != mut))
    print(f"{cv}\t{rl}\tttfbw_p50_us:ttfb_write\t{tt_p50['ttfb_write']*1000:.1f}")
    print(f"{cv}\t{rl}\tttfbw_p50_us:sum_gap\t{wr_gap*1000:.1f}\t{'PASS' if wr_gap <= ATTR_TOL_MS else 'FAIL'}")
    ok &= wr_gap <= ATTR_TOL_MS
    # FL.P1.4.a.a.b.a.a.a: ttfb_handoff = ttfb_wake (request submitted -> connection task's first IO poll) + ttfb_dispatch (that poll -> first write).
    HO = ["ttfb_wake", "ttfb_dispatch"]
    ho_p50 = {k: med(c.get(k, 0.0) for c in calls) for k in HO}
    for k in HO: print(f"{cv}\t{rl}\tttfbh_p50_us:{k}\t{ho_p50[k]*1000:.1f}")
    ho_gap = abs(wr_p50["ttfb_handoff"] - sum(ho_p50[k] for k in HO if k != mut))
    print(f"{cv}\t{rl}\tttfbh_p50_us:ttfb_handoff\t{wr_p50['ttfb_handoff']*1000:.1f}")
    print(f"{cv}\t{rl}\tttfbh_p50_us:sum_gap\t{ho_gap*1000:.1f}\t{'PASS' if ho_gap <= ATTR_TOL_MS else 'FAIL'}")
    ok &= ho_gap <= ATTR_TOL_MS
    # FL.P1.4.a.a.b.a.a.a.a: ttfb_wake = ttfb_wake_call (submit -> Waker::wake) + ttfb_wake_sched (wake -> first IO poll).
    WK = ["ttfb_wake_call", "ttfb_wake_sched"]
    wk_p50 = {k: med(c.get(k, 0.0) for c in calls) for k in WK}
    for k in WK: print(f"{cv}\t{rl}\tttfbk_p50_us:{k}\t{wk_p50[k]*1000:.1f}")
    wk_gap = abs(ho_p50["ttfb_wake"] - sum(wk_p50[k] for k in WK if k != mut))
    print(f"{cv}\t{rl}\tttfbk_p50_us:ttfb_wake\t{ho_p50['ttfb_wake']*1000:.1f}")
    print(f"{cv}\t{rl}\tttfbk_p50_us:sum_gap\t{wk_gap*1000:.1f}\t{'PASS' if wk_gap <= ATTR_TOL_MS else 'FAIL'}")
    ok &= wk_gap <= ATTR_TOL_MS
    # FL.P1.4.a.a.b.a.a.a.a.a.a.a: ttfb_wake_sched = park (wake -> worker unpark) + runq (unpark -> task poll entry) + task (poll entry -> first IO poll).
    SC = ["ttfb_sched_park", "ttfb_sched_runq", "ttfb_sched_task"]
    sc_p50 = {k: med(c.get(k, 0.0) for c in calls) for k in SC}
    for k in SC: print(f"{cv}\t{rl}\tttfbs_p50_us:{k}\t{sc_p50[k]*1000:.1f}")
    sc_gap = abs(wk_p50["ttfb_wake_sched"] - sum(sc_p50[k] for k in SC if k != mut))
    print(f"{cv}\t{rl}\tttfbs_p50_us:ttfb_wake_sched\t{wk_p50['ttfb_wake_sched']*1000:.1f}")
    print(f"{cv}\t{rl}\tttfbs_p50_us:sum_gap\t{sc_gap*1000:.1f}\t{'PASS' if sc_gap <= ATTR_TOL_MS else 'FAIL'}")
    ok &= sc_gap <= ATTR_TOL_MS
    # FL.P1.4.a.a.b.a.a.a.a.a.a.a.a: ttfb_sched_park = busy (wake() -> park entry: session thread still running) + idle (park entry -> unpark); --mutate=ttfb_sched_busy drops busy (red).
    PK = ["ttfb_sched_busy", "ttfb_sched_idle"]
    pk_p50 = {k: med(c.get(k, 0.0) for c in calls) for k in PK}
    for k in PK: print(f"{cv}\t{rl}\tttfbp_p50_us:{k}\t{pk_p50[k]*1000:.1f}")
    pk_gap = abs(sc_p50["ttfb_sched_park"] - sum(pk_p50[k] for k in PK if k != mut))
    print(f"{cv}\t{rl}\tttfbp_p50_us:ttfb_sched_park\t{sc_p50['ttfb_sched_park']*1000:.1f}")
    print(f"{cv}\t{rl}\tttfbp_p50_us:sum_gap\t{pk_gap*1000:.1f}\t{'PASS' if pk_gap <= ATTR_TOL_MS else 'FAIL'}")
    ok &= pk_gap <= ATTR_TOL_MS
    # FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a: ttfb_sched_busy = caller (wake() -> request future's poll returns) + rest (poll return -> connection task's first poll); --mutate=ttfb_busy_caller drops it (red). Names the segment holding >=50%.
    BZ = ["ttfb_busy_caller", "ttfb_busy_rest"]
    bz_p50 = {k: med(c.get(k, 0.0) for c in calls) for k in BZ}
    for k in BZ: print(f"{cv}\t{rl}\tttfbz_p50_us:{k}\t{bz_p50[k]*1000:.1f}")
    bz_gap = abs(pk_p50["ttfb_sched_busy"] - sum(bz_p50[k] for k in BZ if k != mut))
    print(f"{cv}\t{rl}\tttfbz_p50_us:ttfb_sched_busy\t{pk_p50['ttfb_sched_busy']*1000:.1f}")
    print(f"{cv}\t{rl}\tttfbz_p50_us:sum_gap\t{bz_gap*1000:.1f}\t{'PASS' if bz_gap <= ATTR_TOL_MS else 'FAIL'}")
    big = max(BZ, key=lambda k: bz_p50[k]); share = bz_p50[big] / max(pk_p50["ttfb_sched_busy"], 1e-9)
    print(f"{cv}\t{rl}\tttfbz_major_segment\t{big}\t{share*100:.0f}%\t{'PASS' if share >= 0.5 else 'FAIL'}")
    ok &= bz_gap <= ATTR_TOL_MS and share >= 0.5
    # FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a: ttfb_busy_rest = root (caller poll returns -> session root future's poll returns) + post (root returns -> park entry); --mutate=ttfb_rest_root drops it (red). Names the segment holding >=50%.
    RZ = ["ttfb_rest_root", "ttfb_rest_post"]
    rz_p50 = {k: med(c.get(k, 0.0) for c in calls) for k in RZ}
    for k in RZ: print(f"{cv}\t{rl}\tttfbr_p50_us:{k}\t{rz_p50[k]*1000:.1f}")
    rz_gap = abs(bz_p50["ttfb_busy_rest"] - sum(rz_p50[k] for k in RZ if k != mut))
    print(f"{cv}\t{rl}\tttfbr_p50_us:ttfb_busy_rest\t{bz_p50['ttfb_busy_rest']*1000:.1f}")
    print(f"{cv}\t{rl}\tttfbr_p50_us:sum_gap\t{rz_gap*1000:.1f}\t{'PASS' if rz_gap <= ATTR_TOL_MS else 'FAIL'}")
    rbig = max(RZ, key=lambda k: rz_p50[k]); rshare = rz_p50[rbig] / max(bz_p50["ttfb_busy_rest"], 1e-9)
    print(f"{cv}\t{rl}\tttfbr_major_segment\t{rbig}\t{rshare*100:.0f}%\t{'PASS' if rshare >= 0.5 else 'FAIL'}")
    ok &= rz_gap <= ATTR_TOL_MS and rshare >= 0.5
    # FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a: ttfb_rest_root = prewarm (load_url join's prewarm_js arm, polled after the request yields) + other; --mutate=ttfb_root_prewarm drops it (red). Names the segment holding >=50%.
    WZ = ["ttfb_root_prewarm", "ttfb_root_other"]
    wz_p50 = {k: med(c.get(k, 0.0) for c in calls) for k in WZ}
    for k in WZ: print(f"{cv}\t{rl}\tttfbw_p50_us:{k}\t{wz_p50[k]*1000:.1f}")
    wz_gap = abs(rz_p50["ttfb_rest_root"] - sum(wz_p50[k] for k in WZ if k != mut))
    print(f"{cv}\t{rl}\tttfbw_p50_us:ttfb_rest_root\t{rz_p50['ttfb_rest_root']*1000:.1f}")
    print(f"{cv}\t{rl}\tttfbw_p50_us:sum_gap\t{wz_gap*1000:.1f}\t{'PASS' if wz_gap <= ATTR_TOL_MS else 'FAIL'}")
    wbig = max(WZ, key=lambda k: wz_p50[k]); wshare = wz_p50[wbig] / max(rz_p50["ttfb_rest_root"], 1e-9)
    print(f"{cv}\t{rl}\tttfbw_major_segment\t{wbig}\t{wshare*100:.0f}%\t{'PASS' if wshare >= 0.5 else 'FAIL'}")
    ok &= wz_gap <= ATTR_TOL_MS and wshare >= 0.5
    # FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a.a: ttfb_root_prewarm = engine_handle + global_eval + precompile + other (prewarm_js's own sub-stamps); --mutate=<one of them> drops it (red).
    PZ = ["ttfb_pw_engine", "ttfb_pw_global", "ttfb_pw_precompile", "ttfb_pw_other"]
    pz_p50 = {k: med(c.get(k, 0.0) for c in calls) for k in PZ}
    for k in PZ: print(f"{cv}\t{rl}\tttfbp_p50_us:{k}\t{pz_p50[k]*1000:.1f}")
    pz_gap = abs(wz_p50["ttfb_root_prewarm"] - sum(pz_p50[k] for k in PZ if k != mut))
    print(f"{cv}\t{rl}\tttfbp_p50_us:ttfb_root_prewarm\t{wz_p50['ttfb_root_prewarm']*1000:.1f}")
    print(f"{cv}\t{rl}\tttfbp_p50_us:sum_gap\t{pz_gap*1000:.1f}\t{'PASS' if pz_gap <= ATTR_TOL_MS else 'FAIL'}")
    pbig = max(PZ, key=lambda k: pz_p50[k]); pshare = pz_p50[pbig] / max(wz_p50["ttfb_root_prewarm"], 1e-9)
    print(f"{cv}\t{rl}\tttfbp_major_segment\t{pbig}\t{pshare*100:.0f}%\t{'PASS' if pshare >= 0.5 else 'FAIL'}")
    # FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a.a.a.a: the throwaway global is skipped on pooled navigates, so no segment need dominate any more; the
    # gate is instead ttfb_pw_global p50 <= 25 us and ttfb_root_prewarm p50 <= 145 - 100 us (baseline 145 us). MANUK_PREWARM_ALWAYS_GLOBAL=1 restores the old
    # global (red).
    pw_skip = pz_p50["ttfb_pw_global"] * 1000 <= 25 and wz_p50["ttfb_root_prewarm"] * 1000 <= 45
    print(f"{cv}\t{rl}\tpw_global_skipped_p50_us\t{pz_p50['ttfb_pw_global']*1000:.1f}\t{wz_p50['ttfb_root_prewarm']*1000:.1f}\t{'PASS' if pw_skip else 'FAIL'}")
    # An arm that restores the global on purpose (--control-global reference arm) is not held to the skip gate.
    ok &= pz_gap <= ATTR_TOL_MS and (pshare >= 0.5 or pw_skip) and (pw_skip or bool(arm_env))
    # FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a.a.a: ttfb_pw_global = JS_NewGlobalObject (gnew) + evaluate_script("0") (geval); --mutate=<one of them> drops it (red). Names the half holding >=50%.
    GZ = ["ttfb_pw_gnew", "ttfb_pw_geval"]
    gz_p50 = {k: med(c.get(k, 0.0) for c in calls) for k in GZ}
    for k in GZ: print(f"{cv}\t{rl}\tttfbg_p50_us:{k}\t{gz_p50[k]*1000:.1f}")
    gz_gap = abs(pz_p50["ttfb_pw_global"] - sum(gz_p50[k] for k in GZ if k != mut))
    print(f"{cv}\t{rl}\tttfbg_p50_us:ttfb_pw_global\t{pz_p50['ttfb_pw_global']*1000:.1f}")
    print(f"{cv}\t{rl}\tttfbg_p50_us:sum_gap\t{gz_gap*1000:.1f}\t{'PASS' if gz_gap <= ATTR_TOL_MS else 'FAIL'}")
    gbig = max(GZ, key=lambda k: gz_p50[k]); gshare = gz_p50[gbig] / max(pz_p50["ttfb_pw_global"], 1e-9)
    print(f"{cv}\t{rl}\tttfbg_major_segment\t{gbig}\t{gshare*100:.0f}%\t{'PASS' if gshare >= 0.5 else 'FAIL'}")
    ok &= gz_gap <= ATTR_TOL_MS and gshare >= 0.5
    sched_by_arm.setdefault(armname, []).append(wk_p50["ttfb_wake_sched"] * 1000)
    if KEEPALIVE:
        # FL.P1.4.a.a.b gate: on the pooled arm the new-connection stages (resolve + tcp) are 0 on measured navigates (p50).
        pooled_p50 = attr_p50["fetch_resolve"] + attr_p50["fetch_tcp"]
        pooled = pooled_p50 == 0
        print(f"{cv}\t{rl}\tkeepalive_pooled_p50_us:fetch_connect(resolve+tcp)\t{pooled_p50*1000:.1f}\t{'PASS' if pooled else 'FAIL'}")
        ok &= pooled
        # FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a.a.a.a.a (the naming gate): the client wall is partitioned exhaustively into the NAMED stages
        # plus the three derived buckets (session_other, engine_other, transport = wall - call_total). The largest bucket is named when it
        # holds >= 50% of the wall, else the line states "none". The partition check (|wall - sum of buckets| <= 10% of wall, new in this
        # node, not a pre-registered bar) is the red case: --mutate=<stage> drops that bucket from the sum.
        # FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a.a.a.a.a.a: engine_other is split into stamped stages (nav_enter, lu_post_join, build_tail =
        # build_loaded_total minus its four stamped parts, lu_settle_drop, nav_exit) plus engine_unstamped, the remainder. Gate: the
        # remainder is <= 15% of the wall (the bar of this node, not a pre-registered one); --mutate=<one of them> drops it (red).
        ENG = ["nav_enter", "lu_post_join", "build_tail", "lu_settle_drop", "nav_exit"]
        for c in calls: c["build_tail"] = c["build_loaded_total"] - sum(c.get(k, 0) for k in ("pre_load", "load_async", "finish_loading", "service_websockets"))
        eng_st = {k: med(c.get(k, 0.0) for c in calls) for k in ENG}
        eng_unst = med(c["b_navigate_total"] - sum(c.get(k, 0) for k in ("fetch_join_total", "pre_load", "load_async", "finish_loading", "service_websockets") + tuple(ENG)) for c in calls)
        for k in ENG: print(f"{cv}\t{rl}\tengine_stage_p50_us:{k}\t{eng_st[k]*1000:.1f}\t{eng_st[k]/max(wall,1e-9)*100:.1f}%")
        flush_p50 = med(c.get("nav_phase_flush", 0.0) for c in calls)
        print(f"{cv}\t{rl}\tnav_phase_flush_p50_us\t{flush_p50*1000:.1f}\t{flush_p50/max(wall,1e-9)*100:.1f}%")
        un_ok = eng_unst <= 0.15 * wall
        print(f"{cv}\t{rl}\tengine_unstamped_p50_us\t{eng_unst*1000:.1f}\t{eng_unst/max(wall,1e-9)*100:.1f}%\t{'PASS' if un_ok else 'FAIL'}")
        ok &= un_ok
        buckets = [(k, stages[k]) for k in NAMED] + [(k, eng_st[k]) for k in ENG] + [("nav_phase_flush", flush_p50), ("session_other", sess_other - flush_p50), ("engine_unstamped", eng_unst), ("transport", transport)]
        buckets = [(k, v) for k, v in buckets if k != mut]
        part_sum = sum(v for _, v in buckets)
        part_gap = abs(wall - part_sum)
        part_ok = part_gap <= 0.10 * wall
        big_k, big_v = max(buckets, key=lambda kv: kv[1])
        big_share = big_v / max(wall, 1e-9)
        named_k = big_k if big_share >= 0.5 else "none"
        print(f"{cv}\t{rl}\tpooled_partition_gap_p50_us\t{part_gap*1000:.1f}\t{part_gap/max(wall,1e-9)*100:.1f}%\t{'PASS' if part_ok else 'FAIL'}")
        print(f"{cv}\t{rl}\tpooled_largest_stage\t{named_k}\tlargest_bucket={big_k} {big_share*100:.0f}% of client wall\t{'PASS' if part_ok else 'FAIL'}")
        ok &= part_ok
    if NET_TRACE:
        n_nav = N + 5
        traced = kinds.get("req", 0) >= n_nav and kinds.get("body", 0) >= n_nav
        for k in ("connect", "req", "body"): print(f"{cv}\t{rl}\tnet_trace_lines:{k}\t{kinds.get(k, 0)}")
        print(f"{cv}\t{rl}\tnet_trace_check\t{'PASS' if traced else 'FAIL'}")
        ok &= traced
if TIMING_OFF:
    print(f"{cv}\tall\tphase_timing_off_client_wall_p50_ms:median_of_runs\t{med(wall_off_p50):.3f}\truns={len(wall_off_p50)} N={N}")
    print(f"{cv}\tall\tphase_timing_off_client_wall_p95_ms:median_of_runs\t{med(wall_off_p95):.3f}")
    sys.exit(0)
if PINS or CTRL_GLOBAL:
    base_us = med(sched_by_arm["ka"]); named = []
    print(f"{cv}\tcontrol\tttfb_wake_sched_p50_us:ka({'global_per_nav' if CTRL_GLOBAL else 'unpinned'})\t{base_us:.1f}")
    for _, an, _e in ARMS[1:]:
        v = med(sched_by_arm[an]); cut = 1 - v / base_us if base_us else 0
        print(f"{cv}\tcontrol\tttfb_wake_sched_p50_us:{an}\t{v:.1f}\tremoves {cut*100:.0f}%")
        if cut >= 0.5: named.append(an)
    verdict = bool(named)
    print(f"{cv}\tcontrol\tarm_removing_ge50pct\t{','.join(named) or 'none'}\t{'PASS' if verdict else 'FAIL'}")
    ok &= verdict
sys.exit(0 if ok else 1)
