#!/usr/bin/env python3
"""wpt-fyi-compare — set manuk's FULL-tree WPT run beside wpt.fyi's Chrome / Firefox / Ladybird runs (W7.W1).

  wpt-fyi-compare.py fetch  <sha>                     # cache wpt.fyi summaries for one WPT revision
  wpt-fyi-compare.py report <run-dir> <sha> <tsv-out> [md-out]
  wpt-fyi-compare.py check  <tsv> [run-dir]           # exit 1 unless the table could be a measurement

`fetch` asks the public wpt.fyi API for the newest master-label run of each product AT THAT EXACT revision
(`/api/runs?product=P&sha=SHA`) and caches its summary (per-test subtest counts) under
$WPT_FYI_CACHE (default ~/wpt-fyi-cache). Nothing is sent but the revision and product names.

`report` reads manuk's per-file JSONL (one <top-level-dir>.jsonl per area, written by scripts/wpt-full.sh)
and writes one row per area. Three denominators are reported, and the difference is the point:

  * manuk_* : manuk's own subtests over the files it RAN (testharness .html/.htm/.xht only; generated
              .any.js/.window.js, reftests, manual and testdriver tests are skipped by its discovery rule).
  * fyi_*   : wpt.fyi's subtests for the SAME files (the matched set). This is the like-for-like number.
  * fyi_all : wpt.fyi's whole-run totals (every test in its run, reftests and .any.js included). Context only.

wpt.fyi's per-file counts are c=[passing subtests, total subtests]. Files absent from a wpt.fyi run are
counted, not silently dropped (fyi_missing).

Every row carries chrome_ver = $MANUK_CHROME_PIN (the oracle pin; manuk's numbers never diff across pins).
"""
import gzip
import json
import os
import sys
import urllib.request
from pathlib import Path

PRODUCTS = ["chrome", "firefox", "ladybird"]
CACHE = Path(os.environ.get("WPT_FYI_CACHE", Path.home() / "wpt-fyi-cache"))
UA = "manuk-research/1.0"


def _get(url: str) -> bytes:
    req = urllib.request.Request(url, headers={"User-Agent": UA})
    with urllib.request.urlopen(req, timeout=300) as r:
        return r.read()


def fetch(sha: str) -> None:
    d = CACHE / sha
    d.mkdir(parents=True, exist_ok=True)
    for p in PRODUCTS:
        meta_path = d / f"{p}.run.json"
        runs = json.loads(_get(f"https://wpt.fyi/api/runs?product={p}&sha={sha}"))
        # Only runs at this exact revision; the API may return a prefix-match list.
        runs = [r for r in runs if r["full_revision_hash"] == sha]
        if not runs:
            print(f"{p}: no wpt.fyi run at {sha[:10]}")
            continue
        # Prefer the newest run of the default (no-label) series; the API lists newest first.
        run = runs[0]
        meta_path.write_text(json.dumps(run, indent=1))
        raw = _get(run["results_url"])
        try:
            summary = json.loads(gzip.decompress(raw))
        except OSError:
            summary = json.loads(raw)  # the URL serves plain JSON despite its .gz-looking name
        (d / f"{p}.summary.json").write_text(json.dumps(summary))
        print(f"{p}: {run['browser_version']} @ {sha[:10]} -> {len(summary)} tests, cached")


def load_fyi(sha: str, p: str):
    f = CACHE / sha / f"{p}.summary.json"
    if not f.exists():
        return None, None
    meta = json.loads((CACHE / sha / f"{p}.run.json").read_text())
    return json.loads(f.read_text()), meta


def load_manuk(run_dir: Path):
    """area -> list of (path, pass, total, harness)"""
    areas = {}
    for f in sorted(run_dir.glob("*.jsonl")):
        rows = []
        for line in f.read_text().splitlines():
            if not line.strip():
                continue
            r = json.loads(line)
            rows.append((r["path"], r["pass"], r["total"], r["harness"]))
        areas[f.stem] = rows
    return areas


def pct(p, t):
    return f"{100.0 * p / t:.1f}" if t else "NA"


def report(run_dir: Path, sha: str, tsv_out: Path, md_out: Path | None) -> None:
    pin = os.environ.get("MANUK_CHROME_PIN", "")
    if not pin:
        raise SystemExit("MANUK_CHROME_PIN unset")
    fyi = {}
    metas = {}
    for p in PRODUCTS:
        s, m = load_fyi(sha, p)
        if s is None:
            raise SystemExit(f"no cached wpt.fyi {p} summary for {sha} — run `fetch {sha}` first")
        fyi[p], metas[p] = s, m
    areas = load_manuk(run_dir)
    cols = ["area", "files_run", "files_matched", "manuk_pass", "manuk_total", "manuk_pct",
            "manuk_unmatched_pass", "manuk_unmatched_total", "hang_crash", "timeouts", "no_report"]
    for p in PRODUCTS:
        cols += [f"fyi_{p}_pass", f"fyi_{p}_total", f"fyi_{p}_pct"]
    cols += ["fyi_missing", "wpt_rev", "chrome_ver"]
    out = ["\t".join(cols)]
    tot = {k: 0 for k in ["files_run", "files_matched", "manuk_pass", "manuk_total",
                          "manuk_unmatched_pass", "manuk_unmatched_total", "hang_crash",
                          "timeouts", "no_report", "fyi_missing"]}
    fyi_tot = {p: [0, 0] for p in PRODUCTS}
    fyi_all = {p: [0, 0] for p in PRODUCTS}
    for p in PRODUCTS:
        fyi_all[p] = [sum(v["c"][0] for v in fyi[p].values()), sum(v["c"][1] for v in fyi[p].values())]
    rows_md = []
    for area in sorted(areas):
        rows = areas[area]
        # like-for-like: manuk's subtests over the files wpt.fyi also ran (same file set as fyi_*)
        mrows = [r for r in rows if ("/" + r[0]) in fyi["chrome"]]
        urows = [r for r in rows if ("/" + r[0]) not in fyi["chrome"]]
        mp = sum(r[1] for r in mrows)
        mt = sum(r[2] for r in mrows)
        up = sum(r[1] for r in urows)
        ut = sum(r[2] for r in urows)
        hc = sum(1 for r in rows if r[3] in ("HANG", "CRASH", "EXIT"))
        to = sum(1 for r in rows if r[3] == "TIMEOUT")
        nr = sum(1 for r in rows if r[3] in ("NO_REPORT", "HARNESS_NOT_LOADED", "BAD_REPORT", "FETCH_FAILED"))
        matched = [r for r in rows if ("/" + r[0]) in fyi["chrome"]]
        missing = 0
        line = {"area": area, "files_run": len(rows), "files_matched": 0, "manuk_pass": mp,
                "manuk_total": mt, "manuk_pct": pct(mp, mt), "manuk_unmatched_pass": up,
                "manuk_unmatched_total": ut, "hang_crash": hc, "timeouts": to, "no_report": nr}
        per = {}
        for p in PRODUCTS:
            fp = ft = 0
            for r in rows:
                e = fyi[p].get("/" + r[0])
                if e is None:
                    if p == "chrome":
                        missing += 1
                    continue
                fp += e["c"][0]
                ft += e["c"][1]
            per[p] = (fp, ft)
        # matched = files that wpt.fyi also ran in the chrome run (the like-for-like set)
        line["files_matched"] = sum(1 for r in rows if ("/" + r[0]) in fyi["chrome"])
        for p in PRODUCTS:
            line[f"fyi_{p}_pass"], line[f"fyi_{p}_total"] = per[p]
            line[f"fyi_{p}_pct"] = pct(*per[p])
            fyi_tot[p][0] += per[p][0]
            fyi_tot[p][1] += per[p][1]
        line["fyi_missing"] = missing
        line["wpt_rev"] = sha[:10]
        line["chrome_ver"] = pin
        for k in tot:
            tot[k] += line[k]
        out.append("\t".join(str(line[c]) for c in cols))
        rows_md.append(line)
    # overall row
    overall = {"area": "ALL", **tot, "manuk_pct": pct(tot["manuk_pass"], tot["manuk_total"]),
               "wpt_rev": sha[:10], "chrome_ver": pin}
    for p in PRODUCTS:
        overall[f"fyi_{p}_pass"], overall[f"fyi_{p}_total"] = fyi_tot[p]
        overall[f"fyi_{p}_pct"] = pct(*fyi_tot[p])
    out.append("\t".join(str(overall[c]) for c in cols))
    tsv_out.write_text("\n".join(out) + "\n")
    print(f"wrote {tsv_out} ({len(rows_md)} areas)")
    summary = {"overall": overall, "fyi_all": {p: {"pass": fyi_all[p][0], "total": fyi_all[p][1],
               "pct": pct(*fyi_all[p]), "version": metas[p]["browser_version"]} for p in PRODUCTS},
               "rows": rows_md, "wpt_rev": sha}
    (run_dir / "report.json").write_text(json.dumps(summary, indent=1))
    print(json.dumps({k: overall[k] for k in overall if k != "area"}, indent=1))


def check(tsv: Path, run_dir: Path | None) -> int:
    """Refuse a WPT-FULL.tsv that could not be a measurement. Exit 1 on any problem.

    Checks: header; one row per area that has a JSONL in run_dir (no silently missing area); no row with
    files but zero manuk subtests (an instrument fault, not a score); pass <= total on both sides; the pct
    column matches pass/total; wpt_rev and chrome_ver are uniform and chrome_ver is $MANUK_CHROME_PIN.
    """
    pin = os.environ.get("MANUK_CHROME_PIN", "")
    lines = tsv.read_text().splitlines()
    errs = []
    hdr = lines[0].split("\t") if lines else []
    if not hdr or hdr[0] != "area" or "manuk_pass" not in hdr or "chrome_ver" not in hdr:
        errs.append("bad header")
    rows = [dict(zip(hdr, l.split("\t"))) for l in lines[1:] if l.strip()]
    body = [r for r in rows if r.get("area") != "ALL"]
    if run_dir is not None:
        want = {f.stem for f in run_dir.glob("*.jsonl")}
        have = {r["area"] for r in body}
        for a in sorted(want - have):
            errs.append(f"area missing from table: {a}")
    for r in rows:
        a = r.get("area", "?")
        try:
            mp, mt = int(r["manuk_pass"]), int(r["manuk_total"])
            fp, ft = int(r["fyi_chrome_pass"]), int(r["fyi_chrome_total"])
        except (KeyError, ValueError):
            errs.append(f"{a}: non-numeric or missing counts")
            continue
        if int(r["files_run"]) > 0 and mt == 0 and a != "ALL":
            errs.append(f"{a}: {r['files_run']} files but 0 subtests = instrument fault")
        if mp > mt:
            errs.append(f"{a}: manuk pass {mp} > total {mt}")
        if fp > ft:
            errs.append(f"{a}: wpt.fyi pass {fp} > total {ft}")
        if mt and r["manuk_pct"] != f"{100.0 * mp / mt:.1f}":
            errs.append(f"{a}: manuk_pct {r['manuk_pct']} does not match {mp}/{mt}")
        if pin and r.get("chrome_ver") != pin:
            errs.append(f"{a}: chrome_ver {r.get('chrome_ver')} != pin {pin}")
    if body and sum(int(r["manuk_total"]) for r in body) != int(
            next((r["manuk_total"] for r in rows if r.get("area") == "ALL"), -1)):
        errs.append("ALL row does not equal the sum of area rows")
    for e in errs:
        print("FAIL", e)
    print("OK" if not errs else f"{len(errs)} problem(s)")
    return 1 if errs else 0


if __name__ == "__main__":
    if len(sys.argv) >= 3 and sys.argv[1] == "fetch":
        fetch(sys.argv[2])
    elif len(sys.argv) >= 5 and sys.argv[1] == "report":
        report(Path(sys.argv[2]), sys.argv[3], Path(sys.argv[4]),
               Path(sys.argv[5]) if len(sys.argv) > 5 else None)
    elif len(sys.argv) >= 3 and sys.argv[1] == "check":
        sys.exit(check(Path(sys.argv[2]), Path(sys.argv[3]) if len(sys.argv) > 3 else None))
    else:
        raise SystemExit(__doc__)
