#!/usr/bin/env python3
"""FL.0.b: H3 (daily-driver feel vs Chrome) matrix scorecard. One command: python3 scripts/h3-scorecard.py [--runs 3]
Runs scripts/human-ux.py once per run (--runs 1 each, so every metric gets a per-run value and a 3-run band), same
Chrome pin. Scroll p95 is read from the newest 100-site HUMAN-SCORECARD (frame-bench, 3 runs). Writes
docs/sprint/w7/H3-SCORECARD.tsv (one line per metric/run) and prints the band table. No thresholds live here: the
bars are the FINISH-LINE.md H3 row."""
import os, re, subprocess, sys, argparse
ap = argparse.ArgumentParser(); ap.add_argument("--runs", type=int, default=3)
ap.add_argument("--out", default="docs/sprint/w7/H3-SCORECARD.tsv")
ap.add_argument("--scroll-src", default="docs/sprint/w7/HUMAN-SCORECARD-FL.H1-base.txt")
a = ap.parse_args()
pin = os.environ.get("MANUK_CHROME_PIN") or open("docs/sprint/CHROME_PIN").read().strip()
out = []  # (metric, run, manuk, chrome, unit)
for run in range(1, a.runs + 1):
    r = subprocess.run([sys.executable, "scripts/human-ux.py", "--runs", "1"], capture_output=True, text=True)
    if r.returncode != 0: sys.exit("human-ux run %d failed: %s" % (run, r.stderr[-300:]))
    rows = {l.split("\t")[0]: l.split("\t")[4] for l in open("target/human-ux/rows.tsv").read().splitlines()[1:] if len(l.split("\t")) >= 5}
    ev = rows["cold-start"]; m = re.search(r"manuk ([\d.]+)s vs chrome ([\d.]+)s", ev); out.append(("cold_start_s", run, m[1], m[2]))
    m = re.search(r"manuk (\d+)MB vs chrome tree (\d+)MB", rows["mb-per-tab"]); out.append(("mb_per_tab", run, m[1], m[2]))
    m = re.search(r"manuk [\d.]+-[\d.]+ ms vs chrome-screencast [\d.]+-[\d.]+ ms", rows["input-latency"])
    m = re.search(r"manuk ([\d.]+)-[\d.]+ ms vs chrome-screencast ([\d.]+)-", rows["input-latency"]); out.append(("input_p95_ms", run, m[1], m[2]))
    if "chrome_ver=" + pin not in ev: sys.exit("chrome_ver mismatch in run %d" % run)
src = open(a.scroll_src).read().splitlines()
for i, l in enumerate(src, 1):
    if l.startswith("scroll frame p95 ms (median site):"):
        lo, hi = re.findall(r"([\d.]+)-([\d.]+)", l)[0]; out.append(("scroll_p95_median_site_ms", "band", lo + "-" + hi, "-")); sl = i
    if l.startswith("scroll frame p95 ms (worst site, all runs):"):
        out.append(("scroll_p95_worst_site_ms", "max", l.split(":")[1].strip(), "-"))
assert src[0].startswith("chrome_ver=" + pin), "scroll source taken under a different chrome_ver"
def band(vals):
    v = [float(x) for x in vals]; return f"{min(v):g}-{max(v):g}"
for m in ("cold_start_s", "mb_per_tab", "input_p95_ms"):
    rs = [o for o in out if o[0] == m and isinstance(o[1], int)]
    out.append((m, "band", band([o[2] for o in rs]), band([o[3] for o in rs])))
with open(a.out, "w") as f:
    f.write("metric\trun\tmanuk\tchrome\tchrome_ver\tsource\n")
    for m, r, mv, cv in out:
        s = a.scroll_src if m.startswith("scroll") else "scripts/human-ux.py --runs 1 (6 sites, median)"
        f.write(f"{m}\t{r}\t{mv}\t{cv}\t{pin}\t{s}\n")
print(open(a.out).read())
