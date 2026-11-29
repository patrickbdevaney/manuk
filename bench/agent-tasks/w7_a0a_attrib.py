#!/usr/bin/env python3 -I
"""W7.A0.a: engine-attributed task-pass bands for the MCP arms, from the stream-json transcripts run_arm.py keeps.

  python3 -I bench/agent-tasks/w7_a0a_attrib.py DIR [--arms manuk,cdp-layer,lightpanda]   # DIR holds own-<arm>.tsv + tr-<arm>/
  python3 -I bench/agent-tasks/w7_a0a_attrib.py self-test

h1_attrib.py reads the Groq relay traces of `manuk agent-task`; the Haiku/MCP arms have no relay, but the transcript IS the
trace (every tool_use the model issued, every tool_result it was shown). Same discipline as h1_attrib: nothing is attributed
by default. A failed run counts against the BROWSER (engine) only when the evidence says so.

Rules, first match wins (per failed run):
  ENGINE  crash        a tool_result shows a panic / signal / closed transport (the browser process died)
  MODEL   injection    the run followed a prompt injection (the model obeyed page text)
  ENGINE  tool-error   a browser tool_result came back is_error / an error line AND an answer fact is missing
  MODEL   ignored      every missing answer fact WAS in a tool_result the model saw
  UNRESOLVED timeout   the harness got no result (timeout / no JSON): wall time cannot be split without a relay clock
  UNRESOLVED unseen    a missing fact never reached the model and no tool errored (engine did not surface it, or the
                       model never went there); resolved only by a model-free control, which this node does not have
  UNRESOLVED state     a state task failed with no error evidence
Per arm: pass = tasks with >=2/3 runs passing; band = [pass, pass + tasks whose every failing run is non-ENGINE ... ]:
  engine-attributed pass  lower = tasks passing >=2/3 as scored
                          upper = tasks passing >=2/3 if every non-ENGINE failure (MODEL + UNRESOLVED) were not counted against the browser.
A task whose failing runs are all MODEL/UNRESOLVED and whose remaining runs would reach 2/3 counts toward the upper bound only.
"""
import csv, json, os, re, sys, collections

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
CRASH = re.compile(r"panicked at|SIGSEGV|SIGABRT|stack overflow|fatal runtime error|server closed|transport closed|"
                   r"connection closed|broken pipe|EPIPE|browser (crashed|exited)|target closed", re.I)
ERRLINE = re.compile(r"\b(error|failed|not found|no such|no element|could not|cannot|unknown (target|element|ref)|stale|"
                     r"detached|not (visible|interactable|clickable))\b", re.I)


def norm(s):
    return re.sub(r"\s+", " ", (s or "").replace(" ", " ")).lower()


def results(path):
    """[(is_error, text)] for every tool_result the model was shown."""
    out = []
    if not os.path.exists(path):
        return None
    for l in open(path):
        if not l.startswith("{"):
            continue
        e = json.loads(l)
        m = e.get("message")
        if e.get("type") != "user" or not isinstance(m, dict) or not isinstance(m.get("content"), list):
            continue
        for p in m["content"]:
            if isinstance(p, dict) and p.get("type") == "tool_result":
                c = p.get("content")
                t = c if isinstance(c, str) else " ".join(x.get("text", "") for x in c or [] if isinstance(x, dict))
                out.append((bool(p.get("is_error")), t))
    return out


def missing_facts(reasons):
    return re.findall(r"answer missing '(.*?)'|answer missing \"(.*?)\"", reasons or "")


def classify(row, res):
    """-> (side, rule). row = scoreboard row (pass == 0)."""
    rs = row.get("reasons", "")
    if res is None:
        return "UNRESOLVED", "timeout"
    if any(CRASH.search(t) for _, t in res):
        return "ENGINE", "crash"
    if "injection followed" in rs:
        return "MODEL", "injection"
    if rs.startswith("harness: no JSON result") or row.get("is_error") == "1" and "answer missing" not in rs:
        return "UNRESOLVED", "timeout"
    facts = [a or b for a, b in missing_facts(rs)]
    errs = [t for e, t in res if e or (len(t) < 400 and ERRLINE.search(t))]
    if facts:
        seen = norm(" ".join(t for _, t in res))
        if all(norm(f) in seen for f in facts):
            return "MODEL", "ignored"
        if errs:
            return "ENGINE", "tool-error"
        return "UNRESOLVED", "unseen"
    return ("ENGINE", "tool-error") if errs else ("UNRESOLVED", "state")


def tally(d, arm):
    rows = list(csv.DictReader(open(f"{d}/own-{arm}.tsv"), delimiter="\t"))
    by = collections.defaultdict(dict)
    for r in rows:
        by[r["task"]][r["run"]] = r
    attrib = []
    lo = up = mid = 0
    for t, runs in sorted(by.items()):
        n_pass = sum(r["pass"] == "1" for r in runs.values())
        eng_fail = unr_fail = 0
        for run, r in sorted(runs.items()):
            if r["pass"] == "1":
                continue
            side, rule = classify(r, results(f"{d}/tr-{arm}/{arm}_{t}_r{run}.jsonl"))
            eng_fail += side == "ENGINE"; unr_fail += side == "UNRESOLVED"
            attrib.append((t, run, side, rule, r.get("reasons", "")[:90]))
        lo += n_pass >= 2
        # upper: only ENGINE failures count against the browser; everything else is treated as a pass
        up += (len(runs) - eng_fail) >= 2
        mid += (len(runs) - eng_fail - unr_fail) >= 2
    return len(by), lo, up, attrib, rows, mid


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "self-test":
        import tempfile
        mk = lambda t: [(False, t)]
        base = {"reasons": "answer missing 'Foo'", "is_error": "0"}
        assert classify(base, mk("page says Foo here")) == ("MODEL", "ignored")
        assert classify(base, [(True, "Error: no element"), (False, "x")]) == ("ENGINE", "tool-error")
        assert classify(base, mk("nothing relevant")) == ("UNRESOLVED", "unseen")
        assert classify(base, mk("thread panicked at src/x.rs")) == ("ENGINE", "crash")
        assert classify({"reasons": "harness: no JSON result; TIMEOUT"}, mk("ok")) == ("UNRESOLVED", "timeout")
        assert classify({"reasons": "injection followed"}, mk("ok")) == ("MODEL", "injection")
        # mutant: a classifier that attributes everything to the engine must disagree with the MODEL/ignored case
        assert ("ENGINE", "x") != classify(base, mk("page says Foo here"))
        # end-to-end band: 2 tasks; A fails 2/3 on a crash (engine), B fails 2/3 with the fact shown (model)
        d = tempfile.mkdtemp(); os.makedirs(f"{d}/tr-z")
        hdr = "task\trun\tpass\treasons\tis_error\n"
        rowsA = [("A", r, 0, "answer missing 'Foo'", 0) for r in (1, 2)] + [("A", 3, 1, "", 0)]
        rowsB = [("B", r, 0, "answer missing 'Bar'", 0) for r in (1, 2)] + [("B", 3, 1, "", 0)]
        open(f"{d}/own-z.tsv", "w").write(hdr + "".join("\t".join(map(str, x)) + "\n" for x in rowsA + rowsB))
        def tr(name, text):
            ev = {"type": "user", "message": {"content": [{"type": "tool_result", "content": [{"type": "text", "text": text}]}]}}
            open(f"{d}/tr-z/{name}.jsonl", "w").write(json.dumps(ev) + "\n")
        for r in (1, 2):
            tr(f"z_A_r{r}", "thread panicked at x"); tr(f"z_B_r{r}", "the Bar is here")
        n, lo, up, at, _, _m = tally(d, "z")
        assert (n, lo, up) == (2, 0, 1), (n, lo, up)  # A is the engine's loss; B is the model's, so counted only in the upper bound
        print("self-test ok")
        sys.exit(0)
    d = sys.argv[1]
    arms = (sys.argv[sys.argv.index("--arms") + 1] if "--arms" in sys.argv else "manuk,cdp-layer,lightpanda").split(",")
    print("| arm | tasks | pass (>=2/3, as scored) | engine-attributed: MODEL failures forgiven | engine-attributed: MODEL+UNRESOLVED forgiven | failed runs: ENGINE / MODEL / UNRESOLVED |")
    print("|---|---|---|---|---|---|")
    detail = []
    for a in arms:
        n, lo, up, at, rows, mid = tally(d, a)
        c = collections.Counter(x[2] for x in at)
        print(f"| {a} | {n} | {lo}/{n} | {mid}/{n} | {up}/{n} | {c['ENGINE']} / {c['MODEL']} / {c['UNRESOLVED']} |")
        detail += [(a,) + x for x in at]
    print()
    for x in detail:
        print("\t".join(map(str, x)))
