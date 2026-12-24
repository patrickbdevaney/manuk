#!/usr/bin/env python3 -I
"""FL.A7.c.a resumable driver: one condition (ctrl or chg) of the 10-rep live cache A/B, one key, across daily quota resets.

Same task set, group order, arm and row format as `bench/conc/a6.py seq --arms engine-proc-full --reps 10 --keys GROQ_API_KEY_11`
(the seq RNG order is reproduced exactly; a single arm consumes no shuffle randomness). The only addition is resumption:
a (task, rep) group that already has a valid (non-infra) row in OUT/a6-runs.tsv is skipped, and the driver stops
before the key's remaining daily requests (x-ratelimit-remaining-requests, read from every response) would run out,
so no run is cut in half and no run is billed to an exhausted quota as infra.

usage: MANUK_CHROME_PIN=145.0.7632.116 MANUK_MCP_BIN=/path/to/manuk-mcp drive.py OUT_DIR
exit 0 = stopped at the request budget (re-run later) or all 30 groups valid; 2 = usage error.
"""
import csv, json, os, random, sys, threading, urllib.error, urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", "..", ".."))
sys.path.insert(0, os.path.join(ROOT, "bench", "conc")); sys.path.insert(0, os.path.join(ROOT, "scripts"))
import a6, harness, fixtures, layer2  # noqa: E402

ARM = "engine-proc-full"
KEY = "GROQ_API_KEY_11"
MARGIN = 16      # do not start a run unless at least this many daily requests remain (a run is <= MAX_TURNS requests)
HARD_FLOOR = 1   # never send the request that would take the key to zero


class Stop(BaseException):  # BaseException: must not be swallowed by the harness's own except clauses
    pass


remaining = [None]
_real_urlopen = urllib.request.urlopen


def _counting_urlopen(req, *a, **kw):
    if remaining[0] is not None and remaining[0] <= HARD_FLOOR:
        raise Stop("daily request budget exhausted")
    try:
        resp = _real_urlopen(req, *a, **kw); hdrs = resp.headers
    except urllib.error.HTTPError as e:
        hdrs = e.headers; _note(hdrs); raise
    _note(hdrs)
    return resp


def _note(hdrs):
    v = hdrs.get("x-ratelimit-remaining-requests") if hdrs is not None else None
    if v is not None:
        try: remaining[0] = int(v)
        except ValueError: pass


urllib.request.urlopen = _counting_urlopen  # a6.chat calls urllib.request.urlopen


def valid_groups(out):
    p = os.path.join(out, "a6-runs.tsv")
    if not os.path.exists(p): return set()
    with open(p) as f:
        return {(r["task"], int(r["rep"])) for r in csv.DictReader(f, delimiter="\t") if r["arm"] == ARM and r["status"] != "infra" and r["mode"] == "seq"}


def main():
    if len(sys.argv) != 2: sys.exit(__doc__)
    out = sys.argv[1]; pin = harness.pin(); cm = layer2.commit()
    if os.environ.get("MANUK_MCP_BIN", "") == "": sys.exit("refusing: MANUK_MCP_BIN unset")
    k = a6.key(KEY)  # missing key: exit 3 before any row exists
    os.makedirs(out, exist_ok=True)
    json.dump(dict(model=a6.MODEL, reasoning_effort=a6.EFFORT.get("reasoning_effort", "provider-default"), chrome_ver=pin,
                   arms=[ARM], reps=10, keys=[KEY], mcp_bin=os.path.basename(os.environ["MANUK_MCP_BIN"]), driver="drive.py"),
              open(os.path.join(out, "driver.json"), "w"), indent=1)
    srv = fixtures.serve(); threading.Thread(target=srv.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{srv.server_address[1]}"
    # identical group order to a6.py cmd_seq(seed=0): groups = [(t, r) for r in 1..R for t in TASKS]; shuffled
    rng = random.Random(0); groups = [(t, r) for r in range(1, 11) for t in layer2.TASKS]; rng.shuffle(groups)
    arm = harness.Arm(ARM, 1)
    done = valid_groups(out); todo = [g for g in groups if g not in done]
    print(f"resume: {len(done)}/30 valid groups present, {len(todo)} to run, remaining-requests={remaining[0]}", flush=True)
    try:
        for task, rep in todo:
            if remaining[0] is not None and remaining[0] < MARGIN:
                print(f"stop: remaining-requests={remaining[0]} < {MARGIN}; re-run after the daily reset", flush=True); return
            prompt = layer2.PREFIX + layer2.TASKS[task][0].format(base=base)
            turns, meta = [], [pin, cm, a6.MODEL, "seq", 1, ARM, task, rep, 0]
            r = a6.run_task(k, ARM, arm, prompt, layer2.TASKS[task][1], meta, turns)
            a6.wr(os.path.join(out, "a6-turns.tsv"), a6.TURN_COLS, turns)
            a6.wr(os.path.join(out, "a6-runs.tsv"), a6.RUN_COLS, [[pin, cm, a6.MODEL, "seq", 1, ARM, task, rep, 0, r["status"], r["success"], r["turns"], r["wall_s"], r["model_s"], r["throttle_s"], r["browser_s"], r["harness_s"], r["tokens_in"], r["tokens_out"], r["note"], r["cached_tok_est"], r["cached_tok_any"]]])
            if r["status"] == "pass":
                open(os.path.join(out, "a6-traj.jsonl"), "a").write(json.dumps(dict(arm=ARM, task=task, rep=rep, traj=r["traj"], wall_s=r["wall_s"])).replace(base, "{BASE}") + "\n")
            print(task, rep, r["status"], r["wall_s"], f"turns {r['turns']} remaining-requests={remaining[0]}", flush=True)
    except Stop as e:
        # the aborted run wrote no rows (rows are written only after run_task returns); its group is retried next time
        print(f"stop: {e}; remaining-requests={remaining[0]}", flush=True)
        return
    print("all 30 groups have a valid row", flush=True)


if __name__ == "__main__":
    main()
