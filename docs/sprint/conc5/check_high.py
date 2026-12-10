#!/usr/bin/env python3 -I
"""CONC.5.a gate: validate capacity-high.tsv (+ .infra, .brackets) written by bench/conc/high_ladder.py.

Red (exit 1) when any of these fail:
  - a (arm, N) that the plan reached has fewer than 3 attempts (rows + infra); a dropped row turns this red
  - any row lacks chrome_ver = MANUK_CHROME_PIN (145.0.7632.116) or bin_sha256
  - the engine-fork, engine-proc-lean or engine-proc-full bracket is missing from .brackets
  - a bracket's verdict does not match the mean recomputed from the rows (infra = 0)
  - the N=100 re-check of engine-proc-full is missing
usage: python3 -I check_high.py [capacity-high.tsv]    (prints the brackets and the by-N table on success)
"""
import collections, json, os, statistics as st, sys

HERE = os.path.dirname(os.path.abspath(__file__))
PATH = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "capacity-high.tsv"))
PIN = "145.0.7632.116"
ARMS = ["engine-fork", "engine-proc-lean", "engine-proc-full"]
LADDER = [125, 150, 200, 300]
REAL = ("rfc", "w3c", "mdn")
errs = []


def real(r):
    pt = r["per_trace"]
    return sum(int(pt[t].split("/")[0]) for t in REAL) / sum(int(pt[t].split("/")[1]) for t in REAL)


def load_rows(path):
    if not os.path.exists(path): return [], []
    lines = [l.rstrip("\n").split("\t") for l in open(path) if l.strip()]
    hdr, body = lines[0], lines[1:]
    rows = []
    for b in body:
        if len(b) != len(hdr): errs.append(f"row has {len(b)} columns, header has {len(hdr)}"); continue
        rows.append(dict(zip(hdr, b)))
    return hdr, rows


hdr, rows = load_rows(PATH)
infra = []
if os.path.exists(PATH + ".infra"):
    infra = [json.loads(l) for l in open(PATH + ".infra") if l.strip()]
brackets = [json.loads(l) for l in open(PATH + ".brackets") if l.strip()] if os.path.exists(PATH + ".brackets") else []
if not rows and not infra: errs.append("no rows and no infra rows")

per = collections.defaultdict(list)  # (arm, n) -> success values (infra = 0)
for r in rows:
    if r.get("chrome_ver") != PIN: errs.append(f"row {r.get('arm')} N={r.get('n')} run={r.get('run')}: chrome_ver {r.get('chrome_ver')!r} != {PIN}")
    if not r.get("bin_sha256") or len(r["bin_sha256"]) != 64: errs.append(f"row {r.get('arm')} N={r.get('n')}: missing bin_sha256")
    if "real_success" not in r: errs.append(f"row {r.get('arm')} N={r.get('n')}: no real_success column"); continue
    per[(r["arm"], int(r["n"]))].append(float(r["real_success"]))
for i in infra:
    if i.get("chrome_ver") != PIN: errs.append(f"infra {i.get('arm')} N={i.get('n')}: chrome_ver != {PIN}")
    if not i.get("bin_sha256"): errs.append(f"infra {i.get('arm')} N={i.get('n')}: missing bin_sha256")
    per[(i["arm"], int(i["n"]))].append(0.0)

# the N=100 re-check of engine-proc-full
if len(per.get(("engine-proc-full", 100), [])) != 3:
    errs.append(f"engine-proc-full N=100 re-check has {len(per.get(('engine-proc-full', 100), []))} attempts, need 3")

bmap = {}
for b in brackets:
    bmap[(b["arm"], int(b["n"]))] = b
    vals = per.get((b["arm"], int(b["n"])), [])
    if len(vals) != 3: errs.append(f"{b['arm']} N={b['n']}: {len(vals)} attempts, need 3")
    mean = round(st.mean(vals), 4) if vals else 0.0
    if abs(mean - b["mean_real_success"]) > 1e-3: errs.append(f"{b['arm']} N={b['n']}: bracket mean {b['mean_real_success']} != rows {mean}")
    if (mean >= 0.95) != bool(b["ok"]): errs.append(f"{b['arm']} N={b['n']}: verdict ok={b['ok']} contradicts mean {mean}")
    if not b.get("bin_sha256") or b.get("chrome_ver") != PIN: errs.append(f"{b['arm']} N={b['n']}: bracket lacks sha/chrome_ver")

# every arm must have a closed bracket [lo, hi): either a bad N on the ladder, or (open) every N held through 300.
# full's bracket can close at the N=100 re-check itself (then lo is the CONC.5 ladder's 93, not from this file).
brk = {}
for arm in ARMS:
    if (arm, 100) in bmap and not bmap[(arm, 100)]["ok"]:
        brk[arm] = (None, 100); continue  # lo from CONC.5: docs/sprint/conc5/capacity.tsv.brackets (93 ok, 100 bad)
    lo, hi = 100, None
    for n in LADDER:
        b = bmap.get((arm, n))
        if b is None:
            break
        if not b["ok"]:
            hi = n; break
        lo = n
    if hi is None and (arm, LADDER[-1]) not in bmap:
        errs.append(f"{arm}: ladder incomplete (no verdict at N={LADDER[-1]} and no bad N)")
    brk[arm] = (lo, hi)

if errs:
    print("RED:"); [print("  - " + e) for e in errs]
    sys.exit(1)

print(f"GREEN: {len(rows)} rows, {len(infra)} infra cells, brackets:")
for arm in ARMS:
    lo, hi = brk[arm]
    print(f"  {arm}: [{lo if lo is not None else '93 (CONC.5)'},{hi if hi is not None else 'open'})")
print("  by N (mean real-page success, infra=0):")
for arm in ARMS:
    ns = sorted({n for (a, n) in per if a == arm})
    print(f"  {arm}: " + " ".join(f"{n}:{st.mean(per[(arm, n)]):.2f}" for n in ns))
