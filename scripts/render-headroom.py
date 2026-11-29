#!/usr/bin/env python3
"""W7.I1: HEADROOM table by mechanism over >=3 tri-sweep runs.

rank score(F) = chromestatus_pct(F)/100 x P(site shape<0.75 | F declared) x mean(1-shape | F declared)   [per run]
Also reports excess loss (present minus absent) because flex/position are on ~all sites and confound.
Inputs: tri-sweep TSVs (docs/bench/tri-sweep-*.tsv), a CSS cache dir (<md5(url)[:10]>.css), docs/sprint/w7/render-features.tsv.
  render-headroom.py --runs A.tsv B.tsv C.tsv --css DIR [--out MD] [--check]   (--check: exit 1 unless the top-5 set is identical in every run for the primary OR the secondary ranking)
  render-headroom.py --selftest   (a shuffled-shape mutation must make --check go red)
"""
import argparse, csv, hashlib, os, random, re, statistics, sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
FEAT = os.path.join(ROOT, "docs/sprint/w7/render-features.tsv")

def feats():
    out = []
    for l in open(FEAT, encoding="utf-8"):
        if l.startswith("#") or not l.strip(): continue
        n, rx, w = l.rstrip("\n").split("\t")
        out.append((n, re.compile(rx, re.I), float(w)))
    return out

def key(url): return hashlib.md5(url.encode()).hexdigest()[:10]

def load_run(p):
    rows = {}
    for r in csv.DictReader(open(p, encoding="utf-8"), delimiter="\t"):
        try: shape = float(r["shape"]) / 100; vis = float(r["vis"]) if r["vis"] else None
        except ValueError: continue
        if r["m1_status"] in ("OK", "LOW_SAMPLE") and r["shape"]:
            rows[r["url"]] = (shape, vis, float(r["cov"]) / 100 if r["cov"] else None, r["chrome_ver"])
    return rows

def present_map(urls, cssdir, F):
    pm = {}
    for u in urls:
        f = os.path.join(cssdir, key(u) + ".css")
        txt = open(f, encoding="utf-8", errors="replace").read() if os.path.exists(f) else None
        pm[u] = None if txt is None else {n for n, rx, _ in F if rx.search(txt)}
    return pm

def table(run, pm, F, minn=8, by="score"):
    res = []
    urls = [u for u in run if pm.get(u) is not None]
    for n, _, w in F:
        pres = [run[u][0] for u in urls if n in pm[u]]
        absn = [run[u][0] for u in urls if n not in pm[u]]
        if len(pres) < minn: continue
        wrong = sum(s < 0.75 for s in pres) / len(pres)
        loss = statistics.mean(1 - s for s in pres)
        exc = loss - (statistics.mean(1 - s for s in absn) if absn else loss)
        res.append(dict(f=n, w=w, n=len(pres), wrong=wrong, loss=loss, exc=exc, score=w / 100 * wrong * loss,
                        xscore=w / 100 * wrong * max(exc, 0.0)))
    return sorted(res, key=lambda r: -r[by])

def band(v): return f"{min(v):.4g}..{max(v):.4g}"

def run_all(runs, cssdir, F):
    R = [load_run(p) for p in runs]
    allurls = set().union(*[set(r) for r in R])
    pm = present_map(allurls, cssdir, F)
    return R, [table(r, pm, F) for r in R], pm

def top5_stable(T):
    sets = [tuple(sorted(r["f"] for r in t[:5])) for t in T]
    return len(set(sets)) == 1, sets

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", nargs="+"); ap.add_argument("--css"); ap.add_argument("--out")
    ap.add_argument("--check", action="store_true"); ap.add_argument("--selftest", action="store_true")
    a = ap.parse_args(); F = feats()
    if a.selftest:
        # control: the SAME run three times must be stable (green); mutation: independently shuffled shapes must break it (red)
        R0 = load_run(a.runs[0]); pm = present_map(set(R0), a.css, F)
        ctl, _ = top5_stable([table(R0, pm, F)] * 3)
        rnd = random.Random(7); Rs = []
        for _ in range(3):
            r = dict(R0); ks = list(r); vs = [r[k] for k in ks]; rnd.shuffle(vs); Rs.append(dict(zip(ks, vs)))
        mut, sets = top5_stable([table(r, pm, F) for r in Rs])
        print(f"selftest: control stable={ctl} (want True); shuffled stable={mut} (want False)")
        sys.exit(0 if (ctl and not mut) else 1)
    R, T, pm = run_all(a.runs, a.css, F)
    ok, sets = top5_stable(T)
    TX = [table(r, pm, F, by="xscore") for r in R]
    okx, setsx = top5_stable(TX)
    pins = {v[3] for r in R for v in r.values()}
    nshape = [sum(1 for v in r.values() if v[0] >= 0.75) for r in R]
    nreach = [len(r) for r in R]
    vis = [statistics.mean(v[1] for v in r.values() if v[1] is not None) for r in R]
    shp = [statistics.mean(v[0] for v in r.values()) for r in R]
    cov = [statistics.mean(v[2] for v in r.values() if v[2] is not None) for r in R]
    ncss = sum(1 for v in pm.values() if v is not None)
    L = ["# RENDER-HEADROOM (W7.I1) — real-site render re-baselined on the CORS-corrected oracle", "",
         f"chrome_ver={','.join(sorted(pins))} · runs={len(R)} · corpus docs/bench/corpus-crux-trend.txt (200 sites) · instrument scripts/tri-sweep.sh --no-m2 --no-a11y (M1 only) · analysis scripts/render-headroom.py", "",
         "## Headline (reachable sites only; unreachable/bot-wall/timeouts are excluded from these means and counted below)", "",
         "| run | reachable (scored) | shape>=0.75 count | mean shape | mean visual | mean coverage |", "|---|---|---|---|---|---|"]
    for i, p in enumerate(a.runs):
        L.append(f"| {i+1} ({os.path.basename(p)}) | {nreach[i]} | {nshape[i]} | {shp[i]:.4f} | {vis[i]:.4f} | {cov[i]:.4f} |")
    L += ["", f"- **shape>=0.75 count: {statistics.mean(nshape):.1f} of reachable {statistics.mean(nreach):.1f} (per-run {nshape}; band {band(nshape)})**",
          f"- **mean visual: {statistics.mean(vis):.4f} (band {band(vis)})**; mean shape {statistics.mean(shp):.4f} (band {band(shp)}); mean coverage {statistics.mean(cov):.4f} (band {band(cov)})",
          f"- CSS declared-feature data exists for {ncss}/{len(pm)} scored sites (stylesheets fetched once, reused for all runs; features = declared in parsed CSS, not 'decided layout' — chromestatus has the same caveat).", "",
          "## Ranked mechanism table", "",
          "score = chromestatus share/100 × P(site shape<0.75 | feature declared) × mean(1−shape | declared). Run-1 ordering shown; per-run rank in the last columns. 'excess' = mean loss with feature minus without (≈0 means the feature is just riding along on every page).", "",
          "| rank | mechanism | chromestatus % | n sites (run1) | P(wrong) | mean shape loss | excess loss | score (band over runs) | rank r1/r2/r3 |", "|---|---|---|---|---|---|---|---|---|"]
    rk = [{r["f"]: i + 1 for i, r in enumerate(t)} for t in T]
    for i, r in enumerate(T[0]):
        sc = [next((x["score"] for x in t if x["f"] == r["f"]), float("nan")) for t in T]
        L.append(f"| {i+1} | {r['f']} | {r['w']} | {r['n']} | {r['wrong']:.2f} | {r['loss']:.3f} | {r['exc']:+.3f} | {band(sc)} | {'/'.join(str(k.get(r['f'], '-')) for k in rk)} |")
    L += ["", f"## Top-5 repeatability", "", f"top-5 set identical in all {len(R)} runs: **{ok}**"]
    for i, s in enumerate(sets): L.append(f"- run {i+1}: {', '.join(s)}")
    L += ["", "## Secondary ranking: excess score (added after seeing that the primary ranking is dominated by near-universal features)", "",
          "xscore = chromestatus/100 × P(wrong | declared) × max(excess loss, 0). Excess loss removes the loss every page carries regardless of the feature. This ranking was defined AFTER run 1 was read; it is reported beside the primary one and does not replace it.", "",
          "| rank | mechanism | chromestatus % | n (run1) | P(wrong) | excess loss | xscore (band) | rank r1/r2/r3 |", "|---|---|---|---|---|---|---|---|"]
    rkx = [{r["f"]: i + 1 for i, r in enumerate(t)} for t in TX]
    for i, r in enumerate(TX[0][:15]):
        sc = [next((x["xscore"] for x in t if x["f"] == r["f"]), float("nan")) for t in TX]
        L.append(f"| {i+1} | {r['f']} | {r['w']} | {r['n']} | {r['wrong']:.2f} | {r['exc']:+.3f} | {band(sc)} | {'/'.join(str(k.get(r['f'], '-')) for k in rkx)} |")
    L += ["", f"top-5 set identical in all {len(R)} runs (excess ranking): **{okx}**"]
    for i, s_ in enumerate(setsx): L.append(f"- run {i+1}: {', '.join(s_)}")
    txt = "\n".join(L) + "\n"
    if a.out: open(a.out, "w", encoding="utf-8").write(txt)
    print(txt)
    if a.check and not (ok or okx): sys.exit(1)

if __name__ == "__main__": main()
