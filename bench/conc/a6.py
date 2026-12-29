#!/usr/bin/env python3 -I
"""FL.A6: end-to-end agent turnaround. Every turn of the observe-think-act loop is timed and split into
inference (model API call), browser (MCP tools/call round trip) and harness (everything else in the turn).
Driver: Groq by default; Cerebras with A6_PROVIDER=cerebras (both OpenAI-compatible, one named key each, read here only). Arms: engine-proc-full, chrome-mcp, pw-proc.
Subcommands:
  seq   --arms .. --reps R --out DIR        sequential (N=1) tasks, arms interleaved in random order per (task, rep)
  conc  --arm A --n N --tasks-per K --out DIR   N concurrent agents, K tasks each; tasks/min + peak PSS
  mutcheck CLEAN MUT                        exit 1 unless MUT's browser seconds exceed CLEAN's by >= 0.8 s per tool call (A6_MUTATE gate)
  seq --driver agy          the same tasks through the Antigravity CLI (`agy -p`, Gemini; FL.A6.g). The arm's MCP server is a
                            workspace plugin in a per-run temp dir (the owner's agy config is not edited), behind `mcp-proxy`,
                            which times every tools/call. A6_AGY = the binary; missing or signed-out agy exits 3 with no rows.
  mcp-proxy LOG -- CMD..    (internal) stdio pass-through that logs each tools/call round trip
  seq --parallel | --ab-parallel            FL.A6.c: send parallel_tool_calls=true and add PARALLEL_TEXT to the prompt, the same on every
                            arm; --ab-parallel runs control and change (+par) back to back per (task, rep, arm), keys rotate per (task, rep).
  pargate DIR                               FL.A6.c gate: on every arm calls/turn >= 1.5 (all model turns counted) and passes >= control; else exit 1
  report DIR [--rebill]                     per-arm median/p90 s/task, browser share, tasks/min table (markdown)
  selftest                                  stubbed 429/400/slow-reuse: none may land in harness_s
Env: MANUK_CHROME_PIN (required), A6_PROVIDER (groq|cerebras, default groq), A6_KEY (name of the key var; default GROQ_API_KEY_2,
or CEREBRAS_API_KEY for cerebras; a missing key exits 3 before any row is written), A6_MUTATE=sleep1 (1 s added to every
tool call, inside the tool path: the browser share must rise by ~1 s per tool call).
"""
import argparse, json, os, random, re, shutil, signal, statistics, subprocess, sys, tempfile, threading, time, urllib.request, urllib.error

HERE = os.path.dirname(os.path.abspath(__file__)); ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, HERE); sys.path.insert(0, os.path.join(ROOT, "scripts"))
import harness, fixtures, layer2

MUTATE = os.environ.get("A6_MUTATE", "")
PROVIDERS = {  # name -> (chat URL, default key var, default model); A6_MODEL overrides the model
    "groq": ("https://api.groq.com/openai/v1/chat/completions", "GROQ_API_KEY_2", "openai/gpt-oss-120b"),
    "cerebras": ("https://api.cerebras.ai/v1/chat/completions", "CEREBRAS_API_KEY", "gpt-oss-120b"),
}
PROVIDER = os.environ.get("A6_PROVIDER", "groq")
if PROVIDER not in PROVIDERS: sys.exit(f"refusing: A6_PROVIDER={PROVIDER!r} (use groq or cerebras)")
URL, KEY_VAR, _DEFAULT_MODEL = PROVIDERS[PROVIDER]
MODEL = os.environ.get("A6_MODEL", _DEFAULT_MODEL)
MAX_TURNS = 14
# FL.A7.b: gpt-oss reasoning_effort. Unset = the provider default (medium), which fails with HTTP 400 "Parsing failed" on the
# 26-tool list (4/4 on a replayed failing history); low passes it (4/4). Same value for every arm, so the A/B stays equal.
EFFORT = {"reasoning_effort": os.environ["A6_REASONING_EFFORT"]} if os.environ.get("A6_REASONING_EFFORT") else {}
# FL.A7.b.a.a.a.a.a: on a provider HTTP 400 the same request is retried ONCE with the tool list in a seeded new order (4/21 still
# 400 vs 24/35 for a plain retry, FL.A7.b.a.a.a.a). Applies to every arm. DEFAULT ON since FL.A7.b.a.a.a.a.a.a.a (replicated GREEN,
# seed 2); opt out with A6_RETRY_400=off (any value other than "reorder" also disables it).
RETRY_400 = os.environ.get("A6_RETRY_400", "reorder") == "reorder"
RETRY_STATS = {"retried": 0, "cleared": 0}
ARMS = ["engine-proc-full", "chrome-mcp", "pw-proc"]
PARALLEL_TEXT = ("\n\nYou may call several tools in one turn; they run in the order you give them. Whenever a later call's arguments do "
                 "not depend on an earlier call's result, issue them together in the same turn.")
TURN_COLS = ["chrome_ver", "commit", "model", "mode", "n", "arm", "task", "rep", "agent", "turn", "model_s", "throttle_s", "browser_s", "harness_s", "turn_s", "tool", "tokens_in", "tokens_out", "http", "reuse_pct", "cached_tok_provider", "cached_tok_est", "cached_tok_any", "prefill_s", "decode_s", "calls"]
RUN_COLS = ["chrome_ver", "commit", "model", "mode", "n", "arm", "task", "rep", "agent", "status", "success", "turns", "wall_s", "model_s", "throttle_s", "browser_s", "harness_s", "tokens_in", "tokens_out", "note", "cached_tok_est", "cached_tok_any"]
_SEEN = {}  # per (model, arm): every request serialized so far in this process


def _lcp(a, b):
    n = 0; m = min(len(a), len(b))
    while n < m and a[n] == b[n]: n += 1
    return n


def reuse_frac(cur, scope):
    """-> (vs the previous request, vs ANY earlier request of the same scope), as shares of this request's bytes. The second is the hit
    rate an ideal exact-prefix cache (radix tree: vLLM, llama.cpp slots, a provider) reaches across conversations too. The Groq
    account reports cached_tokens only sometimes (256-token blocks), so these are ESTIMATES and the table labels them so."""
    seen = _SEEN.setdefault(scope, []); n = len(cur) or 1
    prev = _lcp(seen[-1], cur) / n if seen else 0.0; anyp = max((_lcp(x, cur) for x in seen), default=0) / n
    seen.append(cur); return prev, anyp


def key(name=None):
    name = name or os.environ.get("A6_KEY", KEY_VAR)
    k = layer2.read_key(os.path.join(ROOT, ".env"), name)
    if not k: print(f"refusing: {name} missing (exit 3, no rows)", file=sys.stderr); sys.exit(3)
    return k


class Infra(Exception):
    def __init__(self, msg, thr=0.0): super().__init__(msg); self.thr = thr


def chat(k, body, retries=6):
    """-> (json, inference seconds, 429/5xx count, throttle seconds). Throttle = the rejected request's round trip PLUS the sleep
    (FL.A6.b); it is reported apart from inference so the row can be flagged. A rejected 400 that is retried is provider
    inference time (the model generated a bad call), so its round trip is added to the inference seconds. Every Infra raised
    here carries `.thr`, the throttle seconds spent before giving up."""
    waited = 0; thr = 0.0; bad = 0.0; reordered = False
    for i in range(retries):
        req = urllib.request.Request(URL, json.dumps(body).encode(), {"Content-Type": "application/json", "Authorization": f"Bearer {k}", "User-Agent": "a6-bench/1"})
        t0 = time.time()
        try:
            with urllib.request.urlopen(req, timeout=120) as r:
                if reordered: RETRY_STATS["cleared"] += 1
                return json.load(r), time.time() - t0 + bad, waited, thr
        except urllib.error.HTTPError as e:
            if e.code in (429, 503, 500, 502):
                ra = e.headers.get("retry-after"); w = min(float(ra) if ra and re.match(r"^[\d.]+$", ra) else 2 ** i, 30)
                time.sleep(w); thr += w if MUTATE == "nobill429" else time.time() - t0; waited += 1; continue
            if e.code == 400 and RETRY_400 and not reordered and body.get("tools"):
                bad += time.time() - t0; reordered = True; RETRY_STATS["retried"] += 1; body = dict(body, tools=list(body["tools"])); random.Random(RETRY_STATS["retried"]).shuffle(body["tools"])
                continue
            raise Infra(f"http {e.code}: {e.read()[:100]!r}", thr)
        except (urllib.error.URLError, TimeoutError, ConnectionError) as e: raise Infra(f"net {e}"[:100], thr)
    raise Infra("rate limited after retries", thr)


def run_task(k, arm_name, arm, prompt, expect, meta, turns_out, parallel=False):
    """One agent doing one task. Returns the run row dict; appends per-turn rows."""
    t_start = time.time(); cmd = arm._cmd(); env = {"MANUK_CHROME": harness.chrome_exe()} if arm_name == "chrome-mcp" else {}
    cli = harness.Stdio(cmd, env); cli.hello()
    traj = []; snaps = []; rows0 = len(turns_out); tm = tb = th = tt_ = 0.0; tin = tout = turns = cest = cany = 0; last = ""; note = ""; status = "ok"
    try:
        tl = cli.call("tools/list", {}).get("result", {}).get("tools", [])
        tools = [{"type": "function", "function": {"name": t["name"], "description": (t.get("description") or "")[:600], "parameters": t.get("inputSchema") or {"type": "object"}}} for t in tl]
        msgs = [{"role": "user", "content": prompt + (PARALLEL_TEXT if parallel else "")}]
        par = {"parallel_tool_calls": True} if parallel else {}
        for ti in range(MAX_TURNS):
            snap = json.dumps(tools) + json.dumps(msgs)  # the LCP over these runs after the task's clock stops (FL.A6.b)
            t_turn = time.time()
            if MUTATE == "lcpclock": reuse_frac(snap, ("mutant",))
            r, ms, w429, thr = chat(k, {"model": MODEL, "messages": msgs, "tools": tools, "temperature": 0, **par, **EFFORT})
            u = r.get("usage") or {}; a, b = u.get("prompt_tokens", 0), u.get("completion_tokens", 0); tin += a; tout += b; turns += 1
            prov = (u.get("prompt_tokens_details") or {}).get("cached_tokens", ""); snaps.append((snap, a))
            m = r["choices"][0]["message"]; msgs.append({x: v for x, v in m.items() if x in ("role", "content", "tool_calls")}); last = m.get("content") or last
            tb_turn = 0.0; tname = ""; step = dict(model_s=round(ms, 3), calls=[])
            for tc in m.get("tool_calls") or []:
                tname = tc["function"]["name"]; t1 = time.time()
                try:
                    args = json.loads(tc["function"]["arguments"] or "{}"); step["calls"].append([tname, args])
                    if MUTATE == "sleep1": time.sleep(1.0)
                    out, err = cli.tool(tname, args)
                except Exception as e: out, err = f"error: {e}", True
                tb_turn += time.time() - t1
                msgs.append({"role": "tool", "tool_call_id": tc["id"], "content": out[:12000]})
            turn_s = time.time() - t_turn; hs = max(0.0, turn_s - ms - thr - tb_turn)
            traj.append(step); tm += ms; tb += tb_turn; th += hs; tt_ += thr
            turns_out.append([*meta, ti + 1, round(ms, 3), round(thr, 3), round(tb_turn, 3), round(hs, 3), round(turn_s, 3), tname, a, b, f"429x{w429}" if w429 else "200", "", prov, "", "", u.get("prompt_time", ""), u.get("completion_time", ""), len(m.get("tool_calls") or [])])
            if not m.get("tool_calls"): break
    except Infra as e: status, note = "infra", str(e); tt_ += e.thr
    finally: cli.close()
    wall = time.time() - t_start
    i_pct, i_est, i_any = (TURN_COLS.index(c) for c in ("reuse_pct", "cached_tok_est", "cached_tok_any"))
    for row, (snap, a) in zip(turns_out[rows0:], snaps):
        rf, rfa = reuse_frac(snap, (MODEL, arm_name)); row[i_pct] = round(rf * 100, 1)
        row[i_est] = round(a * rf); row[i_any] = round(a * rfa); cest += row[i_est]; cany += row[i_any]
    ok = status == "ok" and layer2.score(last, expect)
    return dict(status="infra" if status == "infra" else ("pass" if ok else "fail"), success=int(ok), turns=turns, wall_s=round(wall, 3),
                model_s=round(tm, 3), throttle_s=round(tt_, 3), browser_s=round(tb, 3), harness_s=round(wall - tm - tt_ - tb, 3), tokens_in=tin, tokens_out=tout, cached_tok_est=cest, cached_tok_any=cany, note=note, traj=traj, key_name=None)


AGY = os.environ.get("A6_AGY", os.path.expanduser("~/.local/bin/agy"))
AGY_DEFAULT_MODEL = "gemini-4-hydrogen-low"  # lowest one-shot latency of the four Gemini "-low" models `agy models` lists (2026-12-29)
# Neutral, distinct per arm: agy caches each server's tool schemas by name, so one shared name could serve another arm's list.
AGY_PLUGIN = {"engine-proc-full": "a6a", "chrome-mcp": "a6b", "pw-proc": "a6c"}
AGY_CACHE = os.path.expanduser("~/.gemini/antigravity-cli/mcp/")


def cmd_mcpproxy(a):
    """Stdio MCP pass-through. The clock of a tools/call starts before the request is forwarded, so A6_MUTATE=sleep1 is inside it."""
    ch = subprocess.Popen(a.argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    pending = {}
    def up():
        for line in sys.stdin.buffer:
            try: m = json.loads(line)
            except ValueError: m = None
            if isinstance(m, dict) and m.get("method") == "tools/call":
                pending[m.get("id")] = (m["params"].get("name"), time.time())
                if MUTATE == "sleep1": time.sleep(1.0)
            ch.stdin.write(line); ch.stdin.flush()
        ch.stdin.close()
    threading.Thread(target=up, daemon=True).start()
    with open(a.log, "a") as log:
        for line in ch.stdout:
            try: m = json.loads(line)
            except ValueError: m = None
            if isinstance(m, dict) and "method" not in m and m.get("id") in pending:
                name, t0 = pending.pop(m["id"]); log.write(json.dumps(dict(name=name, t0=t0, t1=time.time())) + "\n"); log.flush()
            sys.stdout.buffer.write(line); sys.stdout.buffer.flush()
    ch.wait()


def agy_ready(model):
    """Exit 3 (before any row or directory) unless agy exists, is signed in and lists `model`."""
    try: p = subprocess.run([AGY, "models"], capture_output=True, text=True, timeout=90, stdin=subprocess.DEVNULL)
    except (OSError, subprocess.TimeoutExpired) as e: print(f"refusing: agy not runnable ({type(e).__name__}) (exit 3, no rows)", file=sys.stderr); sys.exit(3)
    if p.returncode or model not in [l.split("\t")[0].strip() for l in p.stdout.splitlines()]:
        print(f"refusing: agy models rc={p.returncode}, {model!r} not available (signed out?) (exit 3, no rows)", file=sys.stderr); sys.exit(3)


def agy_parse(events, calls, server, t_end):
    """-> (turns, offtool). `events` = [(receive time, event)], `calls` = the proxy log. A turn = one agent_response and the tool
    steps after it (their events can lag, so a turn's own clock can be shorter than model + browser; harness is clamped at 0). browser_s comes from the proxy log only; model_s is agy's own duration of the response step. offtool = every
    tool step that is not a call to the arm's server or a read of agy's cached schema of it, as (name, succeeded)."""
    turns, off, steps = [], [], []; start = None
    for t, ev in events:
        if ev.get("event") == "init": start = t
        if ev.get("event") != "step_update": continue
        s = ev["step_update"]
        if s.get("state") == "ACTIVE" or s.get("step_type") not in ("agent_response", "tool"): continue
        if s["step_type"] == "agent_response":
            u = s.get("usage") or {}; cr = u.get("cache_read_tokens", 0)
            turns.append(dict(start=turns[-1]["end"] if turns else (start or t), done=t, end=t, model_s=float(s.get("duration_seconds") or 0),
                              tin=u.get("input_tokens", 0) + cr, tout=u.get("output_tokens", 0), cached=cr, tool="", browser_s=0, calls=0))
            continue
        name = s.get("tool_name", ""); par = (s.get("tool_info") or {}).get("parameters") or {}
        mine = name == "call_mcp_tool" and par.get("ServerName") == server
        path = os.path.normpath(str(par.get("Path") or par.get("AbsolutePath") or par.get("DirectoryPath") or "/"))
        schema = name in ("read_file", "view_file", "list_dir") and (path + "/").startswith(AGY_CACHE + server + "/")
        if mine and turns: turns[-1]["calls"] += 1; steps.append((par.get("ToolName"), len(turns) - 1))
        if not (mine or schema): off.append((name, s.get("state") == "DONE" and "error" not in (s.get("tool_info") or {})))
        if turns: turns[-1]["end"] = t; turns[-1]["tool"] = par.get("ToolName", name) if mine else name
    if turns: turns[-1]["end"] = max(turns[-1]["end"], min(t_end, events[-1][0]))
    # Calls are matched to steps by name, in order, not by time: agy's events arrive after the fact, so clock windows mis-bill.
    for c in sorted(calls, key=lambda c: c["t0"]):
        j = next((j for j, st in enumerate(steps) if st[0] == c["name"]), None)
        if turns: turns[steps.pop(j)[1] if j is not None else -1]["browser_s"] += c["t1"] - c["t0"]
    return turns, off


def run_agy_task(arm_name, arm, prompt, expect, meta, turns_out):
    """One task through `agy -p`. wall_s includes agy's process start (harness), as `claude -p` rows do."""
    cmd = arm._cmd(); name = AGY_PLUGIN[arm_name]; server = f"{name}_{name}"
    tmp = tempfile.mkdtemp(prefix="a6agy-"); log = os.path.join(tmp, "calls.jsonl"); work = os.path.join(tmp, "ws"); pl = os.path.join(work, ".agents/plugins", name)
    os.makedirs(pl)
    env = {k: os.environ[k] for k in ("MANUK_CHROME_PIN", "A6_MUTATE") if k in os.environ}
    if arm_name == "chrome-mcp": env["MANUK_CHROME"] = harness.chrome_exe()
    json.dump({"name": name}, open(os.path.join(pl, "plugin.json"), "w"))
    json.dump({"mcpServers": {name: {"command": sys.executable, "args": ["-I", os.path.abspath(__file__), "mcp-proxy", log, "--", *cmd], "env": env}}}, open(os.path.join(pl, "mcp_config.json"), "w"))
    # agy also gates an MCP navigate (seen on browser_navigate) behind execute_url: allow the local fixture server only.
    host = re.search(r"http://(127\.0\.0\.1:\d+)", prompt)
    allow = [f"mcp({server}/*)"] + ([f"execute_url({host.group(1)})"] if host else [])
    settings = {"trustedWorkspaces": [work], "permissions": {"allow": allow, "deny": ["command(*)", "write_file(*)", "read_url(*)"]}}
    t_start = time.time()
    p = subprocess.Popen([AGY, "-p", prompt, "--model", MODEL, "--output-format", "stream-json", "--print-timeout", "400s", "--settings", json.dumps(settings)],
                         cwd=work, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, start_new_session=True)
    def kill():
        try: os.killpg(p.pid, signal.SIGKILL)
        except OSError: pass
    timer = threading.Timer(420, kill); timer.start(); err = []
    drain = threading.Thread(target=lambda: err.append(p.stderr.read()), daemon=True); drain.start()
    events = []
    for line in p.stdout:
        try: events.append((time.time(), json.loads(line)))
        except ValueError: pass
    p.wait(); t_end = time.time(); wall = t_end - t_start; timer.cancel(); drain.join(5)
    res = next((e["result"] for _, e in events if e.get("event") == "result"), {})
    calls = [json.loads(l) for l in open(log)] if os.path.exists(log) else []
    turns, off = agy_parse(events, calls, server, t_end)
    shutil.rmtree(tmp, ignore_errors=True)
    for i, t in enumerate(turns):
        ts = t["end"] - t["start"]
        turns_out.append([*meta, i + 1, round(t["model_s"], 3), 0.0, round(t["browser_s"], 3), round(max(0.0, ts - t["model_s"] - t["browser_s"]), 3), round(ts, 3), t["tool"], t["tin"], t["tout"], "200", "", t["cached"], "", "", "", "", t["calls"]])
    answer = res.get("response") or ""; infra = res.get("status") != "SUCCESS" or not turns or not answer
    used = [n for n, ok in off if ok]
    note = (f"rc={p.returncode} status={res.get('status')} {''.join(err)[:120]}" if infra else
            (f"offtool succeeded: {','.join(used)}" if used else f"offtool refused: {','.join(n for n, _ in off)}" if off else ""))
    ok = not infra and not used and layer2.score(answer, expect)
    tm = sum(t["model_s"] for t in turns); tb = sum(c["t1"] - c["t0"] for c in calls)
    return dict(status="infra" if infra else ("pass" if ok else "fail"), success=int(ok), turns=len(turns), wall_s=round(wall, 3), model_s=round(tm, 3), throttle_s=0.0,
                browser_s=round(tb, 3), harness_s=round(wall - tm - tb, 3), tokens_in=sum(t["tin"] for t in turns), tokens_out=sum(t["tout"] for t in turns),
                cached_tok_est="", cached_tok_any="", note=note)


def wr(path, cols, rows):
    new = not os.path.exists(path) or not os.path.getsize(path)
    with open(path, "a") as f:
        if new: f.write("\t".join(cols) + "\n")
        for r in rows: f.write("\t".join("" if x is None else str(x).replace("\t", " ").replace("\n", " ") for x in r) + "\n")


def replay_task(arm_name, arm, traj, expect, meta, turns_out, scale, base):
    """Model-latency-injected replay: the recorded tool calls run for real on a fresh server; the model call is replaced by
    a sleep of the recorded (unthrottled) Groq latency. No provider quota is used. Pass = the expected token appears in a
    tool result of the last tool-calling turn (the engine/browser really reached the state)."""
    t_start = time.time(); env = {"MANUK_CHROME": harness.chrome_exe()} if arm_name == "chrome-mcp" else {}
    cli = harness.Stdio(arm._cmd(), env); cli.hello(); tm = tb = 0.0; seen = ""; note = ""
    try:
        cli.call("tools/list", {})
        for ti, st in enumerate(traj):
            t_turn = time.time(); time.sleep(st["model_s"] * scale); ms = st["model_s"] * scale; tbt = 0.0
            for name, args in st["calls"]:
                t1 = time.time()
                if MUTATE == "sleep1": time.sleep(1.0)
                try: out, err = cli.tool(name, {k: v for k, v in json.loads(json.dumps(args).replace("{BASE}", base)).items() if k != "page"})  # page ids carry a per-process token
                except Exception as e: out, err = f"error: {e}", True
                tbt += time.time() - t1; seen += "\n" + out
            turn_s = time.time() - t_turn; tm += ms; tb += tbt
            turns_out.append([*meta, ti + 1, round(ms, 3), 0.0, round(tbt, 3), round(max(0.0, turn_s - ms - tbt), 3), round(turn_s, 3), st["calls"][-1][0] if st["calls"] else "", "", "", "replay", "", "", "", "", "", "", len(st["calls"])])
    except Exception as e: note = f"replay error {e}"[:100]
    finally: cli.close()
    wall = time.time() - t_start; ok = expect in seen and not note
    return dict(status="pass" if ok else "fail", success=int(ok), turns=len(traj), wall_s=round(wall, 3), model_s=round(tm, 3), throttle_s=0.0, browser_s=round(tb, 3),
                harness_s=round(wall - tm - tb, 3), tokens_in="", tokens_out="", cached_tok_est="", cached_tok_any="", note=note)


def pick_traj(path, arm, task):
    rows = [json.loads(l) for l in open(path)]; rows = sorted([r for r in rows if r["arm"] == arm and r["task"] == task], key=lambda r: r["wall_s"])
    return rows[len(rows) // 2]["traj"] if rows else None


def cmd_seq(a):
    global RETRY_400, MODEL
    agy = a.driver == "agy"
    if agy:
        MODEL = os.environ.get("A6_MODEL", AGY_DEFAULT_MODEL); agy_ready(MODEL)
    keys = [] if agy else a.keys or (["GROQ_API_KEY_2", "GROQ_API_KEY_3", "GROQ_API_KEY_4"] if PROVIDER == "groq" else [os.environ.get("A6_KEY", KEY_VAR)]); pin = harness.pin(); cm = layer2.commit()
    for kn in keys: key(kn)  # every key checked before the output dir or any row exists: missing -> exit 3, no rows
    os.makedirs(a.out, exist_ok=True)
    meta_drv = dict(driver="agy", agy_version=subprocess.run([AGY, "--version"], capture_output=True, text=True, stdin=subprocess.DEVNULL).stdout.strip()) if agy else dict(reasoning_effort=EFFORT.get("reasoning_effort", "provider-default"), retry_400=RETRY_400)
    json.dump(dict(model=MODEL, chrome_ver=pin, parallel="ab" if a.ab_parallel else a.parallel, parallel_text=PARALLEL_TEXT if a.parallel or a.ab_parallel else "", arms=a.arms, reps=a.reps, seed=a.seed, **meta_drv), open(os.path.join(a.out, "driver.json"), "w"), indent=1)
    srv = fixtures.serve(); threading.Thread(target=srv.serve_forever, daemon=True).start(); base = f"http://127.0.0.1:{srv.server_address[1]}"
    rng = random.Random(a.seed); groups = [(t, r) for r in range(1, a.reps + 1) for t in layer2.TASKS]; rng.shuffle(groups)
    arms = {n: harness.Arm(n, 1) for n in a.arms}
    for task, rep in groups:
        conds = rng.sample([False, True], 2) if a.ab_retry else None
        pconds = rng.sample([False, True], 2) if a.ab_parallel else [a.parallel]; gi = groups.index((task, rep))
        prompt = layer2.PREFIX + layer2.TASKS[task][0].format(base=base); order = list(a.arms); rng.shuffle(order)
        for an, retry, par in [(x, y, z) for x in order for y in (conds if conds else [RETRY_400]) for z in pconds]:
            RETRY_400 = retry  # FL.A7.b.a.a.a.a.a.a: --ab-retry runs without/with back to back (random order) per (task, rep), same key
            turns, meta = [], [pin, cm, MODEL, "seq", 1, an + ("+retry" if conds and retry else "") + ("+par" if a.ab_parallel and par else ""), task, rep, 0]
            load = os.getloadavg()[0]
            if agy: r = run_agy_task(an, arms[an], prompt, layer2.TASKS[task][1], meta, turns)
            else: r = run_task(key(keys[(gi if a.ab_parallel else rep - 1) % len(keys)]), an, arms[an], prompt, layer2.TASKS[task][1], meta, turns, par)
            if a.ab_parallel: r["note"] = f"load {load:.0f} {r['note']}".strip()
            wr(os.path.join(a.out, "a6-turns.tsv"), TURN_COLS, turns)
            wr(os.path.join(a.out, "a6-runs.tsv"), RUN_COLS, [[pin, cm, MODEL, "seq", 1, meta[5], task, rep, 0, r["status"], r["success"], r["turns"], r["wall_s"], r["model_s"], r["throttle_s"], r["browser_s"], r["harness_s"], r["tokens_in"], r["tokens_out"], r["note"], r["cached_tok_est"], r["cached_tok_any"]]])
            if r["status"] == "pass" and not agy: open(os.path.join(a.out, "a6-traj.jsonl"), "a").write(json.dumps(dict(arm=meta[5], task=task, rep=rep, traj=r["traj"], wall_s=r["wall_s"])).replace(base, "{BASE}") + "\n")
            print(an, task, rep, r["status"], r["wall_s"], f"model {r['model_s']} throttle {r['throttle_s']} browser {r['browser_s']}", "retry400", RETRY_STATS, r["note"], flush=True)


def cmd_conc(a):
    pin = harness.pin(); cm = layer2.commit(); os.makedirs(a.out, exist_ok=True)
    avail = harness.mem_available_gb()
    minav = float(os.environ.get("A6_MIN_AVAIL_GB", "12"))  # CONC registered 20; the shared box rarely has it (steering rule 3): avail_gb_before is recorded on every row
    if avail < minav: sys.exit(f"refusing: {avail:.1f} GB available < {minav}")
    srv = fixtures.serve(); threading.Thread(target=srv.serve_forever, daemon=True).start(); base = f"http://127.0.0.1:{srv.server_address[1]}"
    arm = harness.Arm(a.arm, a.n); names = list(layer2.TASKS); trajs = {t: pick_traj(a.traj, a.arm, t) for t in names}
    if not all(trajs.values()): sys.exit(f"refusing: no passing recorded trajectory for every task on {a.arm}")
    res, turns = [], []; lock = threading.Lock()
    samp = harness.Sampler(0.25); samp.start(); gate = threading.Barrier(a.n + 1)
    def agent(i):
        gate.wait()
        for j in range(a.tasks_per):
            task = names[(i + j) % len(names)]; prompt = layer2.PREFIX + layer2.TASKS[task][0].format(base=base); tt = []
            meta = [pin, cm, MODEL, "replay", a.n, a.arm, task, a.rep, i]
            r = replay_task(a.arm, arm, trajs[task], layer2.TASKS[task][1], meta, tt, a.scale, base)
            with lock: res.append([pin, cm, MODEL, "replay", a.n, a.arm, task, a.rep, i, r["status"], r["success"], r["turns"], r["wall_s"], r["model_s"], r["throttle_s"], r["browser_s"], r["harness_s"], r["tokens_in"], r["tokens_out"], r["note"], "", ""]); turns.extend(tt)
    ths = [threading.Thread(target=agent, args=(i,)) for i in range(a.n)]
    for t in ths: t.start()
    gate.wait(); t0 = time.time()
    for t in ths: t.join()
    wall = time.time() - t0; samp.stop_.set(); arm.stop()
    wr(os.path.join(a.out, "a6-turns.tsv"), TURN_COLS, turns); wr(os.path.join(a.out, "a6-runs.tsv"), RUN_COLS, res)
    ok = sum(r[10] for r in res); infra = sum(r[9] == "infra" for r in res)
    wr(os.path.join(a.out, "a6-conc.tsv"), ["chrome_ver", "commit", "model", "arm", "n", "rep", "tasks", "passed", "infra", "wall_s", "tasks_per_min", "passed_per_min", "peak_pss_mb", "peak_nproc", "avail_gb_before"],
       [[pin, cm, MODEL, a.arm, a.n, a.rep, len(res), ok, infra, round(wall, 1), round(len(res) / wall * 60, 2), round(ok / wall * 60, 2), round(samp.peak / 1024, 1), samp.nproc, round(avail, 1)]])
    print(a.arm, a.n, f"tasks {len(res)} pass {ok} infra {infra} wall {wall:.1f}s -> {ok / wall * 60:.2f} passed/min peak {samp.peak / 1024:.0f} MB", flush=True)


def band(xs): return f"{statistics.median(xs):.2f} [{min(xs):.2f}-{max(xs):.2f}]" if xs else "-"


def pct(xs, q):
    xs = sorted(xs); return xs[min(len(xs) - 1, int(round(q * (len(xs) - 1))))] if xs else None


def rd(p):
    L = [l.rstrip("\n").split("\t") for l in open(p)]; return [dict(zip(L[0], r)) for r in L[1:]]


def rebill(runs, turns):
    """Re-score rows written before FL.A6.b: on a turn that hit a 429/5xx, `harness_s` was the rejected requests' round trips.
    Move it to `throttle_s` (turn and run), in memory; the raw files are not edited. Rows written since need no flag."""
    k = lambda r: tuple(r[c] for c in ("commit", "model", "mode", "n", "arm", "task", "rep", "agent")); moved = {}
    for t in turns:
        if t["http"].startswith("429"):
            h = float(t["harness_s"]); moved[k(t)] = moved.get(k(t), 0.0) + h
            t["throttle_s"] = float(t["throttle_s"]) + h; t["harness_s"] = 0.0
    for r in runs:
        h = moved.pop(k(r), 0.0); r["throttle_s"] = float(r["throttle_s"]) + h; r["harness_s"] = float(r["harness_s"]) - h
    # turn rows with no run row would silently drop time from the re-score (a killed batch): refuse
    if any(moved.values()): sys.exit(f"refusing: {len(moved)} rebilled tasks have no run row")


def cmd_report(a):
    """Headline = UNTHROTTLED seconds (wall minus provider 429 waits: free-tier TPM is 8000, which would otherwise be what is measured)."""
    runs = [r for r in rd(os.path.join(a.dir, "a6-runs.tsv")) if r["mode"] == "seq"]; out = []
    tp = os.path.join(a.dir, "a6-turns.tsv"); turns = [t for t in rd(tp) if t["mode"] == "seq"] if os.path.exists(tp) else []
    if a.rebill: rebill(runs, turns)
    mb = lambda r: float(r["model_s"]) + float(r["browser_s"])
    un = lambda r: float(r["wall_s"]) - float(r["throttle_s"])
    out.append("| arm | runs ok / pass / infra | median s/task unthrottled [per-rep medians min-max] | p90 s/task [per-rep] | median s/task incl. 429 waits | model+browser s/task [per-rep medians] | model s | browser s | harness s | throttle s | worst per-turn harness s / mean | browser share of unthrottled wall [per-rep] | turns |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|")
    for arm in sorted({r["arm"] for r in runs}):
        rs = [r for r in runs if r["arm"] == arm and r["status"] != "infra"]; reps = sorted({r["rep"] for r in rs})
        med = [statistics.median(un(r) for r in rs if r["rep"] == p) for p in reps]
        p90 = [pct([un(r) for r in rs if r["rep"] == p], 0.9) for p in reps]
        sh = [sum(float(r["browser_s"]) for r in rs if r["rep"] == p) / sum(un(r) for r in rs if r["rep"] == p) * 100 for p in reps]
        f = lambda c: statistics.median(float(r[c]) for r in rs)
        hs = [float(t["harness_s"]) for t in turns if t["arm"] == arm]
        mbm = [statistics.median(mb(r) for r in rs if r["rep"] == p) for p in reps]
        out.append(f"| {arm} | {len(rs)} / {sum(int(r['success']) for r in rs)} / {sum(r['arm'] == arm and r['status'] == 'infra' for r in runs)} | {band(med)} | {band(p90)} | {statistics.median(float(r['wall_s']) for r in rs):.1f} | {band(mbm)} | {f('model_s'):.2f} | {f('browser_s'):.2f} | {f('harness_s'):.2f} | {f('throttle_s'):.2f} | {max(hs, default=0):.3f} / {statistics.mean(hs) if hs else 0:.3f} | {band(sh)} % | {statistics.median(int(r['turns']) for r in rs)} |")
    arms_ok = {a_: [r for r in runs if r["arm"] == a_ and r["status"] != "infra"] for a_ in {r["arm"] for r in runs}}
    base = arms_ok.get("chrome-mcp")
    if base:
        for label, fn in (("s/task unthrottled", un), ("model+browser s/task", mb)):
            def per(rs): return {p: statistics.median(fn(r) for r in rs if r["rep"] == p) for p in {r["rep"] for r in rs}}
            for arm, rs in sorted(arms_ok.items()):
                if arm == "chrome-mcp" or not rs: continue
                b, m = per(base), per(rs); q = [b[p] / m[p] for p in sorted(set(b) & set(m))]
                mid = statistics.median(b.values()) / statistics.median(m.values())  # as the headline rows: ratio of the medians
                out.append(f"\nratio chrome-mcp / {arm}, {label}: {mid:.2f}x [{min(q):.2f}-{max(q):.2f} per rep]")
    if turns:
        ts = [t for t in turns if t.get("cached_tok_est")]
        out.append("\n| arm | est. reuse vs previous request per rep | est. reuse vs any earlier request (radix) per rep | prefill s/turn | decode s/turn | browser s/turn | provider-reported cached_tokens / prompt tokens per rep |\n|---|---|---|---|---|---|---|")
        for arm in sorted({t["arm"] for t in ts}):
            at = [t for t in ts if t["arm"] == arm]; reps = sorted({t["rep"] for t in at})
            rr = [sum(float(t["cached_tok_est"]) for t in at if t["rep"] == p) / max(1, sum(float(t["tokens_in"]) for t in at if t["rep"] == p)) * 100 for p in reps]
            ra = [sum(float(t["cached_tok_any"]) for t in at if t["rep"] == p) / max(1, sum(float(t["tokens_in"]) for t in at if t["rep"] == p)) * 100 for p in reps]
            rp = [sum(float(t["cached_tok_provider"] or 0) for t in at if t["rep"] == p) / max(1, sum(float(t["tokens_in"]) for t in at if t["rep"] == p)) * 100 for p in reps]
            g = lambda c: statistics.mean(float(t[c]) for t in at if t[c] not in ("", None)) if any(t[c] not in ("", None) for t in at) else float("nan")
            out.append(f"| {arm} | {band(rr)} % | {band(ra)} % | {g('prefill_s'):.3f} | {g('decode_s'):.3f} | {g('browser_s'):.3f} | {band(rp)} % |")
    cp = os.path.join(a.dir, "a6-conc.tsv")
    if os.path.exists(cp):
        out.append("\n| arm | N | rep | tasks | passed | infra | tasks/min | passed/min | peak PSS MB | procs | avail GB before |\n|---|---|---|---|---|---|---|---|---|---|---|")
        for r in sorted(rd(cp), key=lambda r: (r["arm"], int(r["n"]), r["rep"])):
            out.append(f"| {r['arm']} | {r['n']} | {r['rep']} | {r['tasks']} | {r['passed']} | {r['infra']} | {r['tasks_per_min']} | {r['passed_per_min']} | {r['peak_pss_mb']} | {r['peak_nproc']} | {r['avail_gb_before']} |")
    print("\n".join(out))


def cmd_pargate(a):
    runs = [r for r in rd(os.path.join(a.dir, "a6-runs.tsv")) if r["mode"] == "seq"]; turns = [t for t in rd(os.path.join(a.dir, "a6-turns.tsv")) if t["mode"] == "seq"]
    arms = sorted({r["arm"].split("+")[0] for r in runs}); fails = []; un = lambda r: float(r["wall_s"]) - float(r["throttle_s"])
    ok = lambda arm: [r for r in runs if r["arm"] == arm and r["status"] != "infra"]
    print("| arm | runs ctrl/+par | passes ctrl/+par | infra ctrl/+par | calls/turn ctrl | calls/turn +par | turns/task ctrl/+par | median s/task unthrottled ctrl/+par |\n|---|---|---|---|---|---|---|---|")
    for arm in arms:
        c, p = ok(arm), ok(arm + "+par")
        def cpt(name, rs):
            keys = {(r["task"], r["rep"]) for r in rs}; ts = [t for t in turns if t["arm"] == name and (t["task"], t["rep"]) in keys]
            return sum(int(t["calls"]) for t in ts) / len(ts) if ts else 0.0
        cc, cp = cpt(arm, c), cpt(arm + "+par", p); pc, pp = (sum(int(r["success"]) for r in x) for x in (c, p))
        tt = lambda rs: statistics.mean(int(r["turns"]) for r in rs) if rs else 0
        inf = [sum(r["arm"] == n and r["status"] == "infra" for r in runs) for n in (arm, arm + "+par")]
        print(f"| {arm} | {len(c)}/{len(p)} | {pc}/{pp} | {inf[0]}/{inf[1]} | {cc:.2f} | {cp:.2f} | {tt(c):.1f}/{tt(p):.1f} | {statistics.median(map(un, c)) if c else 0:.2f}/{statistics.median(map(un, p)) if p else 0:.2f} |")
        if cp < 1.5: fails.append(f"{arm} calls/turn {cp:.2f} < 1.5")
        if pp < pc: fails.append(f"{arm} passes {pp} < control {pc}")
        if len(p) < a.min_runs or len(c) < a.min_runs: fails.append(f"{arm} scored runs {len(c)}/{len(p)} < {a.min_runs}")
    for suffix, label in (("", "control"), ("+par", "parallel")):
        b, m = ok("chrome-mcp" + suffix), ok("engine-proc-full" + suffix)
        if not (b and m): continue
        per = lambda rs: {p: statistics.median(un(r) for r in rs if r["rep"] == p) for p in {r["rep"] for r in rs}}
        pb, pm = per(b), per(m); q = [pb[k] / pm[k] for k in sorted(set(pb) & set(pm))]
        print(f"\nratio chrome-mcp / engine-proc-full, {label}: {statistics.median(pb.values()) / statistics.median(pm.values()):.2f}x [{min(q):.2f}-{max(q):.2f} per rep]")
    print("\nGATE " + ("RED: " + "; ".join(fails) if fails or not arms else "GREEN"))
    sys.exit(1 if fails or not arms else 0)


def cmd_selftest(a):
    """Stubbed provider and MCP server, no quota, no browser. A 429 (0.3 s round trip, 0.2 s retry-after), a retried 400 and a
    slow reuse estimate must each land outside harness_s. Red controls: A6_MUTATE=nobill429 | lcpclock exit 1."""
    global URL, RETRY_400, reuse_frac
    import http.server
    plan = []; seen = []; reply = []; ran = []
    class H(http.server.BaseHTTPRequestHandler):
        def log_message(self, *x): pass
        def do_POST(self):
            seen.append(json.loads(self.rfile.read(int(self.headers["Content-Length"])))); code = plan.pop(0) if plan else 200
            if code != 200: time.sleep(0.3)
            body = json.dumps({"choices": [{"message": reply.pop(0) if reply and code == 200 else {"role": "assistant", "content": "done"}}], "usage": {"prompt_tokens": 10, "completion_tokens": 1}} if code == 200 else {"error": "stub"}).encode()
            self.send_response(code); self.send_header("Content-Length", str(len(body)))
            if code == 429: self.send_header("retry-after", "0.2")
            self.end_headers(); self.wfile.write(body)
    class Cli:
        def __init__(self, *x): pass
        def hello(self): pass
        def close(self): pass
        def call(self, *x): return {"result": {"tools": []}}
        def tool(self, name, args): ran.append(name); return "ok", False
    class Arm:
        def _cmd(self): return []
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H); threading.Thread(target=srv.serve_forever, daemon=True).start()
    URL = f"http://127.0.0.1:{srv.server_address[1]}/"; RETRY_400 = False; harness.Stdio = Cli; real = reuse_frac
    def slow(*x): time.sleep(0.3); return real(*x)
    reuse_frac = slow; fails = []
    def one(label, codes, retry400=False):
        global RETRY_400
        plan[:] = codes; RETRY_400 = retry400; turns = []
        if retry400: chat_body = {"tools": [1, 2]}; _, ms, _, thr = chat("k", chat_body); return ms, thr
        r = run_task("k", "stub", Arm(), "p", "done", [""] * 9, turns)
        hs = [t[TURN_COLS.index("harness_s")] for t in turns]
        print(f"{label}: status {r['status']} model {r['model_s']} throttle {r['throttle_s']} harness/turn {hs} harness/task {r['harness_s']}")
        return r, hs
    def check(name, ok):
        if not ok: fails.append(name)
    r, hs = one("429 then 200", [429]); check("429 round trip + sleep in throttle_s", r["throttle_s"] >= 0.49); check("429 turn harness <= 0.05", hs and max(hs) <= 0.05)
    r, hs = one("429 x6", [429] * 6); check("exhausted retries keep their throttle_s", r["status"] == "infra" and r["throttle_s"] >= 2.9)
    ms, thr = one("400 retried", [400], True); print(f"400 retried: model {ms:.3f} throttle {thr:.3f}"); check("rejected 400 round trip in model_s", ms >= 0.3 and thr == 0)
    two = {"role": "assistant", "tool_calls": [{"id": str(i), "type": "function", "function": {"name": n, "arguments": "{}"}} for i, n in enumerate(("a", "b"))]}
    for par in (True, False):
        seen.clear(); ran.clear(); reply[:] = [two]; turns = []
        run_task("k", "stub", Arm(), "p", "done", [""] * 9, turns, par)
        check(f"parallel={par} request", seen[0].get("parallel_tool_calls") is (True if par else None) and (PARALLEL_TEXT in seen[0]["messages"][0]["content"]) == par)
        check("two calls in one turn both run, answered and counted", ran == ["a", "b"] and [m.get("tool_call_id") for m in seen[1]["messages"][2:]] == ["0", "1"] and [t[TURN_COLS.index("calls")] for t in turns] == [2, 0])
    srv.shutdown()
    def step(t, **kw): return (t, {"event": "step_update", "step_update": dict(state="DONE", **kw)})
    def tool(t, name, **par): return step(t, step_type="tool", tool_name=name, tool_info={"parameters": par})
    ev = [(0.0, {"event": "init"}), step(2.0, step_type="agent_response", duration_seconds=1.5, usage={"input_tokens": 5, "cache_read_tokens": 3}),
          tool(2.2, "read_file", Path=AGY_CACHE + "s/nav.json"), tool(3.0, "call_mcp_tool", ServerName="s", ToolName="nav"),
          step(4.0, step_type="agent_response", duration_seconds=0.5), tool(4.5, "read_url_content", Url="x"), tool(4.6, "read_file", Path=AGY_CACHE + "s/../x")]
    tn, off = agy_parse(ev, [dict(name="nav", t0=1.3, t1=1.9)], "s", 5.0)
    check("agy turns", len(tn) == 2 and tn[0]["tin"] == 8 and abs(tn[0]["browser_s"] - 0.6) < 1e-9 and tn[1]["browser_s"] == 0 and tn[0]["tool"] == "nav" and [t["calls"] for t in tn] == [1, 0])
    check("agy offtool", [n for n, _ in off] == ["read_url_content", "read_file"])
    print("selftest FAIL: " + "; ".join(fails) if fails else "selftest OK")
    sys.exit(1 if fails else 0)


def cmd_mutcheck(a):
    """The A6_MUTATE=sleep1 gate: the injected 1 s per tool call must land in browser_s (not model or harness)."""
    def tot(d):
        rs = [r for r in rd(os.path.join(d, "a6-runs.tsv"))]; ts = [t for t in rd(os.path.join(d, "a6-turns.tsv")) if t["tool"]]
        return sum(float(r["browser_s"]) for r in rs), sum(float(r["wall_s"]) for r in rs), sum(int(t.get("calls") or 1) for t in ts)
    cb, cw, cn = tot(a.clean); mb, mw, mn = tot(a.mut); rise = mb - cb
    print(f"clean browser {cb:.2f}s / wall {cw:.2f}s = {cb / cw * 100:.1f}% ; mutated browser {mb:.2f}s / wall {mw:.2f}s = {mb / mw * 100:.1f}% ; rise {rise:.2f}s over {mn} tool calls (need >= {0.8 * mn:.1f})")
    sys.exit(0 if mn and rise >= 0.8 * mn else 1)


def main():
    ap = argparse.ArgumentParser(); sp = ap.add_subparsers(dest="cmd", required=True)
    s = sp.add_parser("seq"); s.add_argument("--driver", choices=["chat", "agy"], default="chat", help="chat = A6_PROVIDER's API; agy = Antigravity CLI"); s.add_argument("--arms", nargs="+", default=ARMS); s.add_argument("--reps", type=int, default=3); s.add_argument("--out", required=True); s.add_argument("--seed", type=int, default=0); s.add_argument("--ab-retry", action="store_true"); s.add_argument("--parallel", action="store_true"); s.add_argument("--ab-parallel", action="store_true"); s.add_argument("--keys", nargs="+", default=None, help="key var names, rotated per rep; default groq: GROQ_API_KEY_2..4, cerebras: CEREBRAS_API_KEY")
    c = sp.add_parser("conc"); c.add_argument("--arm", required=True); c.add_argument("--n", type=int, required=True); c.add_argument("--tasks-per", type=int, default=3); c.add_argument("--rep", type=int, default=1); c.add_argument("--out", required=True); c.add_argument("--traj", required=True); c.add_argument("--scale", type=float, default=1.0)
    r = sp.add_parser("report"); r.add_argument("dir"); r.add_argument("--rebill", action="store_true", help="for rows written before FL.A6.b: move 429-turn harness_s to throttle_s")
    sp.add_parser("selftest")
    g = sp.add_parser("pargate"); g.add_argument("dir"); g.add_argument("--min-runs", type=int, default=9, help="scored (non-infra) runs needed per arm and condition")
    x = sp.add_parser("mcp-proxy"); x.add_argument("log"); x.add_argument("argv", nargs="+")
    m = sp.add_parser("mutcheck"); m.add_argument("clean"); m.add_argument("mut")
    a = ap.parse_args(); {"seq": cmd_seq, "conc": cmd_conc, "report": cmd_report, "selftest": cmd_selftest, "pargate": cmd_pargate, "mcp-proxy": cmd_mcpproxy, "mutcheck": cmd_mutcheck}[a.cmd](a)


if __name__ == "__main__": main()
