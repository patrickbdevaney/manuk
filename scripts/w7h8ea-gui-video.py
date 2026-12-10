#!/usr/bin/env python3
"""W7.H8.e.a gate: do the 4 priced corpus pages show a MOVING progressive <video> in the shell GUI human render?

Per page, N runs of `manuk render <url> --gui-path --media-shots 0,1.5` (the GUI's media drive, headless: fetch ->
MediaSet::load -> confined OS decoder -> advance -> paint). A run PASSES iff some <video> box (non-zero size) has a
different pixel hash at t=0 and t=1.5 s (>= 1 s apart) AND is non-uniform (>= 8 quantised colours in the later
frame). A page passes iff >= 2 of 3 runs pass; the gate is GREEN iff >= 3 of the 4 pages pass.
  --env KEY=VAL   extra env for the manuk child (the red control: --env MANUK_NO_OS_DECODER=1)
  --selftest      classifier red-control: identical hashes / flat colours must FAIL
Rows -> docs/sprint/w7/gui-video.tsv (chrome_ver column = the pinned Chrome the corpus was priced under).
"""
import argparse, os, re, subprocess, sys
PAGES = [("h09", "https://www.theguardian.com/international"), ("h13", "https://vimeo.com/"),
         ("h20", "https://www.amazon.com/"), ("h35", "https://github.com/")]
SHOT = re.compile(r"media-shot i=(\d+) t=(\S+) node=(\d+) rect=\S+ box=(\d+),(\d+),(\d+),(\d+) hash=(\w+) colours=(\d+)")
def judge(out, mutate=False):
    shots = {}
    for m in SHOT.finditer(out):
        i, t, node, _, _, w, h, hs, col = m.groups()
        shots.setdefault(node, {})[int(i)] = (float(t), int(w), int(h), hs, int(col))
    for node, s in shots.items():
        if 0 in s and 1 in s:
            (t0, w0, h0, h_0, _), (t1, w1, h1, h_1, c1) = s[0], s[1]
            moved = h_0 != h_1 or mutate
            if w1 > 0 and h1 > 0 and t1 - t0 >= 1.0 and moved and c1 >= 8:
                return True
    return False
def selftest():
    a = "media-shot i=0 t=0 node=1 rect=0,0,9,9 box=0,0,9,9 hash=aa colours=50\nmedia-shot i=1 t=1.5 node=1 rect=0,0,9,9 box=0,0,9,9 hash=bb colours=50"
    still = a.replace("hash=bb", "hash=aa"); flat = a.replace("colours=50", "colours=1")
    zero = a.replace("box=0,0,9,9", "box=0,0,0,0")
    ok = judge(a) and not judge(still) and not judge(flat) and not judge(zero) and judge(still, mutate=True)
    print("selftest", "GREEN" if ok else "RED"); return 0 if ok else 1
def main():
    ap = argparse.ArgumentParser(); ap.add_argument("--runs", type=int, default=3); ap.add_argument("--env", action="append", default=[])
    ap.add_argument("--selftest", action="store_true"); ap.add_argument("--out", default="docs/sprint/w7/gui-video.tsv")
    ap.add_argument("--pages", default="h09,h13,h20,h35"); a = ap.parse_args()
    if a.selftest: return selftest()
    pin = os.environ.get("MANUK_CHROME_PIN") or open("docs/sprint/CHROME_PIN").read().strip()
    env = dict(os.environ); env.update(kv.split("=", 1) for kv in a.env)
    rows, passed = [], 0
    for pid, url in PAGES:
        if pid not in a.pages.split(","): continue
        oks = []
        for r in range(1, a.runs + 1):
            try:
                o = subprocess.run(["./target/release/manuk", "render", url, "--gui-path", "--media-shots", "0,1.5", "-o", f"/tmp/w7h8ea-{pid}.png"],
                                   capture_output=True, text=True, timeout=240, env=env).stdout
            except subprocess.TimeoutExpired:
                o = ""
            oks.append(judge(o)); touch = open(".git/sprint-working", "a"); touch.close(); os.utime(".git/sprint-working")
            print(pid, "run", r, "PASS" if oks[-1] else "fail", flush=True)
        ok = sum(oks) >= 2; passed += ok
        rows.append(f"{pid}\t{url}\t{sum(oks)}/{a.runs}\t{int(ok)}\t{','.join(a.env) or '-'}\t{pin}")
    print(f"pages passing: {passed}/{len(rows)} -> {'GREEN' if passed >= 3 else 'RED'}")
    if not a.env and len(rows) == 4:
        open(a.out, "w").write("id\turl\truns_pass\tpage_pass\tenv\tchrome_ver\n" + "\n".join(rows) + "\n")
    return 0 if passed >= 3 else 1
sys.exit(main())
