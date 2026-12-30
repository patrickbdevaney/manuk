#!/usr/bin/env python3
"""test262 against ownjs (FL.J1.b). Same corpus rule as W7.T2 (docs/sprint/w7/JS-SCORECARD.md pre-registration):
test262 rev 380d42b7, test/built-ins + test/language, minus Temporal, intl402, *_FIXTURE*; flags:[module] = SKIP.
Each test runs sloppy and/or strict per flags as `ownjs <file>`; no $262 host beyond a bare object, so tests needing
createRealm/agent/detach count as FAIL.  Negative tests pass only if the error text contains the expected type.
Exit code 101 (Rust panic) or a signal is counted as PANIC (reported separately; it is also not a pass).
usage: t262.py --root <test262> --out FILE [--runs 3] [--jobs 8] [--limit N]    |    t262.py --selfcheck
"""
import argparse, concurrent.futures as cf, hashlib, os, re, resource, subprocess, sys, tempfile, collections
REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
BIN = os.path.join(os.environ.get("CARGO_TARGET_DIR", os.path.join(REPO, "target")), "release", "ownjs")
HOST = "var $262={global:this,gc:function(){},evalScript:function(s){return 0},agent:{}};\n"

def meta(src):
    m = re.search(r"/\*---(.*?)---\*/", src, re.S)
    inc, flags, neg = [], [], None
    if m:
        body = m.group(1)
        def lst(key):
            mm = re.search(r"^%s:\s*(.*)$" % key, body, re.M)
            if not mm: return None
            v = mm.group(1).strip()
            if v.startswith("["): return [x.strip() for x in v.strip("[]").split(",") if x.strip()]
            out = []
            for l in body[mm.end():].splitlines()[1:]:
                if l.strip().startswith("- "): out.append(l.strip()[2:].strip())
                elif l.strip(): break
            return out
        inc, flags = lst("includes") or [], lst("flags") or []
        nm = re.search(r"^negative:\s*\n(?:\s+.*\n)*?\s+type:\s*(\w+)", body, re.M)
        if nm: neg = nm.group(1)
    return inc, flags, neg

def _lim(): resource.setrlimit(resource.RLIMIT_AS, (4 << 30, 4 << 30))

def run_file(root, rel, mutant=False, timeout=10):
    src = open(os.path.join(root, rel), encoding="utf-8", errors="replace").read()
    inc, flags, neg = meta(src)
    if "module" in flags: return ("SKIP", "module")
    raw = "raw" in flags
    pre = HOST
    if not raw:
        h = lambda n: open(os.path.join(root, "harness", n), encoding="utf-8", errors="replace").read()
        pre += h("assert.js") + h("sta.js")
        if "async" in flags: pre += h("doneprintHandle.js")
        for i in inc: pre += h(i)
    modes = [True] if "onlyStrict" in flags else ([False] if ("noStrict" in flags or raw) else [False, True])
    worst = None
    for strict in modes:
        code = ('"use strict";\n' if strict else "") + pre + "\n" + src
        with tempfile.NamedTemporaryFile("w", suffix=".js", delete=False) as f:
            f.write(code); p = f.name
        try:
            r = subprocess.run([BIN, p], capture_output=True, text=True, timeout=timeout, preexec_fn=_lim)
            rc, out, err = r.returncode, r.stdout, r.stderr
        except subprocess.TimeoutExpired:
            rc, out, err = -999, "", ""
        finally:
            os.unlink(p)
        if rc == -999: res = ("FAIL", "timeout")
        elif rc == 101 or rc < 0 or "panicked at" in err: res = ("PANIC", (err.strip().splitlines() or ["signal %d" % rc])[-1][:100])
        else:
            msg = next((l.split("\t", 1)[1] for l in out.splitlines() if l.startswith("ERROR\t")), None)
            if neg:
                res = ("PASS", "") if (rc != 0 and msg and neg in msg) else ("FAIL", "negative %s: %s" % (neg, msg))
            elif rc == 0: res = ("PASS", "")
            else: res = ("FAIL", msg or "exit %d" % rc)
            if res[0] == "PASS" and "async" in flags and "Test262:AsyncTestComplete" not in out: res = ("FAIL", "async not completed")
        if mutant: res = ("PASS", "")
        if res[0] != "PASS": return res
        worst = res
    return worst

def run_all(root, files, jobs, mutant=False):
    with cf.ThreadPoolExecutor(jobs) as ex:
        return list(ex.map(lambda r: run_file(root, r, mutant), files))

def lines(files, res):
    return ["%s %s%s" % (s, f, (" :: " + m.replace("\n", " ")) if m else "") for f, (s, m) in zip(files, res)]

def corpus(root):
    out = []
    for top in ("test/built-ins", "test/language"):
        for d, _, fs in os.walk(os.path.join(root, top)):
            for n in fs:
                rel = os.path.relpath(os.path.join(d, n), root)
                if n.endswith(".js") and not re.search(r"/(Temporal|intl402)/|_FIXTURE", "/" + rel): out.append(rel)
    return sorted(out)

def selfcheck():
    root = os.path.join(REPO, "bench/own-js/t262-canary")
    files = ["pass-1.js", "fail-throw.js", "fail-assert.js", "neg-ok.js", "neg-wrong.js"]
    want = ["PASS", "FAIL", "FAIL", "PASS", "FAIL"]
    got = [r[0] for r in run_all(root, files, 2)]
    mut = [r[0] for r in run_all(root, files, 2, mutant=True)]
    print("real  ", got); print("mutant", mut)
    ok = got == want and mut != want
    print("SELFCHECK", "ok: harness verdicts match canaries and the always-pass mutant is detected" if ok else "FAIL")
    return 0 if ok else 1

def main():
    ap = argparse.ArgumentParser(); ap.add_argument("--root"); ap.add_argument("--out"); ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--jobs", type=int, default=8); ap.add_argument("--limit", type=int); ap.add_argument("--selfcheck", action="store_true")
    a = ap.parse_args()
    if a.selfcheck: sys.exit(selfcheck())
    files = corpus(a.root)[: a.limit]
    digs = []
    for r in range(a.runs):
        res = run_all(a.root, files, a.jobs); ls = lines(files, res)
        d = hashlib.sha256("\n".join(ls).encode()).hexdigest(); digs.append(d)
        c = collections.Counter(s for s, _ in res)
        print("run %d: pass=%d fail=%d panic=%d skip=%d sha=%s" % (r + 1, c["PASS"], c["FAIL"], c["PANIC"], c["SKIP"], d[:12]), flush=True)
        try: os.utime(os.path.join(REPO, ".git/sprint-working"), None)  # watchdog heartbeat; absent in a worktree
        except OSError: pass
    open(a.out, "w").write("\n".join(ls) + "\n")
    print("IDENTICAL" if len(set(digs)) == 1 else "NONDETERMINISTIC", len(files), "files")
    sys.exit(0 if len(set(digs)) == 1 else 1)
if __name__ == "__main__": main()
