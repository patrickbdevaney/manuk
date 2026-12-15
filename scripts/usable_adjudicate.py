#!/usr/bin/env python3
"""USABLE.0.b: per-site adjudication of rubric artifacts on the human corpus.

Reads the FROZEN scorecard output (rows.json written by scripts/human-scorecard.py; the rubric itself is NOT
edited here) and the adjudication table docs/sprint/w7/USABLE-ADJUDICATION.tsv, then reports broken% twice:
  as-scored   : exactly the scorecard's numbers (noref excluded from the denominator)
  adjudicated : as-scored, except sites whose adjudication row says override=usable count as usable in every run
                (and enter the denominator). Only sites whose Chrome reference is a bot wall or error page qualify.

Usage:
  scripts/usable_adjudicate.py [--rows DIR/rows.json] [--adj TSV] [--corpus TSV]   # print both numbers
  scripts/usable_adjudicate.py --check [--corpus TSV] [--adj TSV]                   # validate table; exit 1 on any problem

--check exits 1 when: the table header is wrong; a site id is not in the corpus; a url differs from the corpus;
an id is duplicated; override is not usable|none; an override=usable row has no bot-wall/error reference recorded;
or (if --rows exists) the rows mix chrome_ver values.
"""
import argparse, csv, json, os, sys

HEADER = ["site_id", "url", "override", "ref_kind", "ref_shows", "engine_readable", "rationale", "evidence"]
REF_KINDS = {"botwall", "error-page"}


def load_corpus(path):
    with open(path) as f:
        rows = [l.rstrip("\n").split("\t") for l in f if l.strip()]
    return {r[0]: r[2] for r in rows[1:]}


def load_adj(path):
    with open(path, newline="") as f:
        rd = csv.reader(f, delimiter="\t")
        header = next(rd)
        out = [dict(zip(header, r)) for r in rd if r and any(c.strip() for c in r)]
    return header, out


def validate(adj_path, corpus_path, rows_path):
    problems = []
    corpus = load_corpus(corpus_path)
    header, adj = load_adj(adj_path)
    if header != HEADER:
        problems.append(f"header is {header}, want {HEADER}")
    seen = set()
    for r in adj:
        sid = r.get("site_id", "")
        if sid in seen: problems.append(f"{sid}: duplicate row")
        seen.add(sid)
        if sid not in corpus:
            problems.append(f"{sid}: not in corpus {corpus_path} (site removed or mistyped)")
            continue
        if r.get("url") != corpus[sid]:
            problems.append(f"{sid}: url {r.get('url')!r} != corpus {corpus[sid]!r}")
        if r.get("override") not in ("usable", "none"):
            problems.append(f"{sid}: override must be usable|none, got {r.get('override')!r}")
        if r.get("override") == "usable" and r.get("ref_kind") not in REF_KINDS:
            problems.append(f"{sid}: override=usable needs ref_kind in {sorted(REF_KINDS)}, got {r.get('ref_kind')!r}")
    if rows_path and os.path.exists(rows_path):
        rows = json.load(open(rows_path))
        pins = {x.get("chrome_ver") for x in rows}
        if len(pins) != 1: problems.append(f"rows mix chrome_ver values: {sorted(map(str, pins))}")
    return problems, corpus, adj


def numbers(rows, adj):
    ov = {r["site_id"] for r in adj if r.get("override") == "usable"}
    out = {}
    for label, adjudicated in (("as-scored", False), ("adjudicated", True)):
        per = []
        for run in sorted({x["run"] for x in rows}):
            rr = [dict(x) for x in rows if x["run"] == run]
            if adjudicated:
                for x in rr:
                    if x["id"] in ov: x["cls"] = "usable"
            scored = [x for x in rr if x["cls"] != "noref"]
            n = len(scored) or 1
            per.append({c: 100.0 * sum(1 for x in scored if x["cls"] == c) / n for c in ("usable", "degraded", "broken")}
                       | {"n": len(scored), "noref": len(rr) - len(scored)})
        out[label] = per
    return out, ov


def band(vals):
    return f"{min(vals):.1f}-{max(vals):.1f}" if vals else "n/a"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--rows", default="target/human-scorecard-USABLE0b/rows.json")
    ap.add_argument("--adj", default="docs/sprint/w7/USABLE-ADJUDICATION.tsv")
    ap.add_argument("--corpus", default="docs/sprint/w7/human-corpus.tsv")
    ap.add_argument("--check", action="store_true")
    a = ap.parse_args()
    problems, corpus, adj = validate(a.adj, a.corpus, a.rows)
    if a.check:
        for p in problems: print("FAIL:", p)
        print(f"usable_adjudicate --check: {len(adj)} adjudicated sites, {len(problems)} problem(s)")
        sys.exit(1 if problems else 0)
    if problems:
        for p in problems: print("FAIL:", p)
        sys.exit(1)
    if not os.path.exists(a.rows):
        print(f"no rows file at {a.rows}; run scripts/human-scorecard.py first"); sys.exit(2)
    rows = json.load(open(a.rows))
    out, ov = numbers(rows, adj)
    print(f"chrome_ver={rows[0]['chrome_ver']} runs={len(out['as-scored'])} overrides={sorted(ov)}")
    for label in ("as-scored", "adjudicated"):
        per = out[label]
        print(f"{label:12s} broken%: {band([p['broken'] for p in per])}  usable%: {band([p['usable'] for p in per])}"
              f"  degraded%: {band([p['degraded'] for p in per])}  scored/run: {[p['n'] for p in per]}  noref/run: {[p['noref'] for p in per]}")


if __name__ == "__main__":
    main()
