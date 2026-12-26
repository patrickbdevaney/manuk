#!/usr/bin/env python3
"""USABLE.0.a.b.b.a.a: where does twitch.tv's load budget go? Reads 3 render runs and prints a per-phase ledger.

Usage (run with -I, after the runs exist):
  python3 -I scripts/twitch-budget.py target/twitch-budget/r1 target/twitch-budget/r2 target/twitch-budget/r3 \
      [--out docs/sprint/w7/twitch-budget.md] [--tsv docs/sprint/w7/twitch-budget.tsv]

Each run dir holds what `target/release/manuk render https://www.twitch.tv/ ...` wrote under
  MANUK_NET_TRACE=<dir>/net.tsv   (engine/net/src/nettrace.rs: one `<t_us>\t<kind>\t<fields>` line per event)
  MANUK_PHASE_TIMING=1            (stderr: `phase <name> <ms>` from engine/js)
  /usr/bin/time -f ...            (time.txt: wall/user/sys seconds, rc)
Metrics per run:
  * phase ledger: `phase` trace lines (name, us), summed per name (ms)
  * forced reflows: `reflow forced` lines, each charged the cascade_pass+layout_pass pair just before it
  * duplicate fetches: `req` lines (url in f[2], dur_us in f[4]); every request after the first for a url
    is a duplicate; its duration is the wasted time
  * span ledger: every trace kind whose f[2] is an integer (cascade_pass, layout_pass, ...) summed in ms
Exit status 1 when a run is missing its trace, when a run has no forced-reflow or request events (the
trace did not record a load), or when the 3-run spread of wall or of the forced-reflow total is >= 20%
(the node's stability gate). The gate is red on a broken input: see the mutation run in the node notes.
"""
import argparse
import collections
import os
import re
import statistics
import sys

SPREAD_MAX = 0.20
COVERAGE_MIN = 0.90  # USABLE.0.a.b.b.a.a.a: named spans must cover >= 90% of the traced window
NOT_SPANS = ("phase", "reflow", "epoch")  # `phase` lines are aggregates of other spans; they would cover the window by construction
TOP_SPANS = ("dynscript_wait", "layout_pass", "dynscript_eval")  # the three named costs (see docs/sprint/w7/twitch-budget.md)


def parse_trace(path):
    out = {"phases": collections.Counter(), "spans": collections.Counter(), "span_n": collections.Counter(),
           "forced_n": 0, "forced_ms": 0.0, "reqs": [], "events": 0}
    last_cascade = last_layout = 0
    out["iv"] = []  # (start_us, end_us, kind): every named span, for the coverage union
    req_start = {}
    if not os.path.exists(path):
        return None
    for line in open(path, encoding="utf-8", errors="replace"):
        f = line.rstrip("\n").split("\t")
        if len(f) < 2:
            continue
        out["events"] += 1
        out["last_us"] = int(f[0]) if f[0].isdigit() else out.get("last_us", 0)
        kind = f[1]
        try:
            t_us = int(f[0])
            if kind in ("dns", "connect") and len(f) >= 4:
                out["iv"].append((t_us - int(f[3]), t_us, kind))
            elif kind == "req" and len(f) >= 5:
                st = int(f[3])
                req_start[f[2]] = st
                out["iv"].append((st, st + int(f[4]), "req"))
            elif kind == "body" and f[2] in req_start:
                out["iv"].append((req_start[f[2]], t_us, "body"))
            elif kind not in NOT_SPANS + ("q",) and len(f) >= 3 and re.fullmatch(r"\d+", f[2] or ""):
                out["iv"].append((t_us - int(f[2]), t_us, kind))
        except ValueError:
            pass
        if kind == "phase" and len(f) >= 4:
            try:
                out["phases"][f[2]] += int(f[3]) / 1000.0
            except ValueError:
                pass
        elif kind == "req" and len(f) >= 5:
            try:
                method = f[8] if len(f) >= 9 else "?"
                out["reqs"].append((f[2], int(f[3]) / 1000.0, int(f[4]) / 1000.0, method))  # (url, start ms, dur ms, method)
            except ValueError:
                pass
        elif kind == "reflow" and len(f) >= 3 and f[2] == "forced":
            out["forced_n"] += 1
            out["forced_ms"] += (last_cascade + last_layout) / 1000.0
            last_cascade = last_layout = 0
        elif kind != "epoch" and len(f) >= 3 and re.fullmatch(r"\d+", f[2] or ""):
            us = int(f[2])
            out["span_n"][kind] += 1
            out["spans"][kind] += us / 1000.0
            if kind == "cascade_pass":
                last_cascade = us
            elif kind == "layout_pass":
                last_layout = us
    return out


LOOP_FILES = ("event_loop_tick.js", "event_loop_micro.js", "event_loop_micro_one.js")
OWNER_MIN = 0.80  # USABLE.0.a.b.b.a.a.a.a: owner-tagged lines must cover >= 80% of event-loop eval time


def owner_ledger(path):
    """(loop_us, {owner: us}, tagged_us). loop_us = js_eval time of the event-loop task/microtask evals;
    owners come from `js_owner <dur_us> <task|micro> <callback source>` lines (engine/js event_loop.rs)."""
    loop_us, tagged, own = 0, 0, collections.Counter()
    if not os.path.exists(path):
        return 0, own, 0
    for line in open(path, encoding="utf-8", errors="replace"):
        f = line.rstrip("\n").split("\t")
        if len(f) >= 4 and f[1] == "js_eval" and f[3] in LOOP_FILES and f[2].isdigit():
            loop_us += int(f[2])
        elif len(f) >= 5 and f[1] == "js_owner" and f[2].isdigit():
            own[f"{f[3]}: {f[4]}"] += int(f[2])
            tagged += int(f[2])
    return loop_us, own, tagged


INNER_MIN = 0.70  # USABLE.0.a.b.b.a.a.a.a.a: the top-5 inner functions must cover >= 70% of each generic owner's samples
INNER_N = 5


def inner_ledger(path, own):
    """For the two largest owners in `own` (the generic ones), {owner key: (owner_us, samples, [(function, samples)])}.
    Reads `js_stack <count> <task|micro> <samples in window> <owner[:100]> <stack, innermost first>` lines (written
    with MANUK_JS_SAMPLE=1); the inner function is the stack's innermost frame, line:col stripped."""
    out = {}
    if not os.path.exists(path):
        return out
    top = {k[:len("task: ") + 100] if k.startswith("task") else k[:len("micro: ") + 100]: us for k, us in own.most_common(2)}
    fn = collections.defaultdict(collections.Counter)
    for line in open(path, encoding="utf-8", errors="replace"):
        f = line.rstrip("\n").split("\t")
        if len(f) >= 7 and f[1] == "js_stack" and f[2].isdigit():
            key = f"{f[3]}: {f[5]}"
            if key in top:
                fn[key][re.sub(r":\d+:\d+$", "", f[6].split(" < ")[0])] += int(f[2])
    for key, us in top.items():
        out[key] = (us, sum(fn[key].values()), fn[key].most_common(INNER_N))
    return out


def coverage(tr):
    """(covered_fraction, window_us, uncovered gaps [(start_us, len_us)] sorted longest first, per-kind exclusive-ish us).

    Window = 0 .. last event. Covered = the union of every named span's [start, end] (JS evals, scripts, waits,
    cascade/layout, requests, connects). Overlaps are counted once."""
    end = tr.get("last_us", 0)
    if end <= 0:
        return 0.0, 0, [], {}
    ivs = sorted((max(0, a), min(end, b), k) for a, b, k in tr["iv"] if b > a)
    gaps, cur, covered = [], 0, 0
    for a, b, _k in ivs:
        if a > cur:
            gaps.append((cur, a - cur))
        if b > cur:
            covered += b - max(a, cur)
            cur = b
    if cur < end:
        gaps.append((cur, end - cur))
    gaps.sort(key=lambda g: -g[1])
    return covered / end, end, gaps, {}


def dup_stats(reqs):
    seen = collections.Counter()
    dup_n, dup_ms, dup_by_url = 0, 0.0, collections.Counter()
    # a duplicate is a repeat of the same (method, url); CORS OPTIONS preflights and POSTs to one URL are not repeats
    for url, _start, dur, method in reqs:
        key = (method, url)
        seen[key] += 1
        if seen[key] > 1:
            dup_n += 1
            dup_ms += dur
            dup_by_url[f"{method} {url}"] += 1
    return dup_n, dup_ms, dup_by_url, len({u for _m, u in seen})


def parse_stderr_phases(path):
    tot = collections.Counter()
    if not os.path.exists(path):
        return tot
    for line in open(path, encoding="utf-8", errors="replace"):
        m = re.match(r"phase (\S+) ([\d.]+)$", line.strip())
        if m:
            tot[m.group(1)] += float(m.group(2))
    return tot


def parse_time(path):
    res = {"wall": None, "user": None, "sys": None, "rc": None}
    if not os.path.exists(path):
        return res
    for line in open(path):
        for k, v in re.findall(r"(wall|user|sys|rc)=([\d.]+)", line):
            res[k] = float(v)
    return res


def spread(vals):
    v = [x for x in vals if x is not None]
    if len(v) < 2 or statistics.median(v) == 0:
        return None
    return (max(v) - min(v)) / statistics.median(v)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("runs", nargs="+")
    ap.add_argument("--out")
    ap.add_argument("--tsv")
    ap.add_argument("--owners", action="store_true",
                    help="gate only the event-loop owner ledger (USABLE.0.a.b.b.a.a.a.a); skip coverage/stability gates")
    a = ap.parse_args()
    data = []
    problems = []
    for d in a.runs:
        tr = parse_trace(os.path.join(d, "net.tsv"))
        if tr is None:
            problems.append(f"{d}: no net.tsv (trace missing)")
            continue
        if tr["forced_n"] == 0 or not tr["reqs"]:
            problems.append(f"{d}: trace has forced_reflows={tr['forced_n']} requests={len(tr['reqs'])}; not a load")
        dn, dms, dby, uniq = dup_stats(tr["reqs"])
        t = parse_time(os.path.join(d, "time.txt"))
        data.append(dict(dir=d, tr=tr, dup_n=dn, dup_ms=dms, dup_by=dby, uniq=uniq, time=t,
                         js=parse_stderr_phases(os.path.join(d, "stderr.txt"))))
    if not data:
        print("\n".join(problems) or "no runs", file=sys.stderr)
        return 1

    lines = []
    tsv = ["run\tmetric\tvalue"]
    for r in data:
        for k in ("wall", "user", "sys"):
            tsv.append(f"{os.path.basename(r['dir'])}\t{k}_s\t{r['time'][k]}")
        tsv.append(f"{os.path.basename(r['dir'])}\tforced_reflows\t{r['tr']['forced_n']}")
        tsv.append(f"{os.path.basename(r['dir'])}\tforced_reflow_ms\t{r['tr']['forced_ms']:.1f}")
        tsv.append(f"{os.path.basename(r['dir'])}\trequests\t{len(r['tr']['reqs'])}")
        tsv.append(f"{os.path.basename(r['dir'])}\ttrace_end_s\t{r['tr'].get('last_us', 0)/1e6:.2f}")
        tsv.append(f"{os.path.basename(r['dir'])}\tduplicate_requests\t{r['dup_n']}")
        tsv.append(f"{os.path.basename(r['dir'])}\tduplicate_ms\t{r['dup_ms']:.1f}")
        for k, v in sorted(r["tr"]["phases"].items()):
            tsv.append(f"{os.path.basename(r['dir'])}\tphase:{k}_ms\t{v:.1f}")
        for k, v in sorted(r["tr"]["spans"].items()):
            tsv.append(f"{os.path.basename(r['dir'])}\tspan:{k}_ms\t{v:.1f}")

    # ---- summary across runs ----
    names = [os.path.basename(r["dir"]) for r in data]
    def row(label, vals, fmt="{:.1f}"):
        ok = [v for v in vals if v is not None]
        if not ok:
            return f"| {label} | - | - |"
        sp = spread(ok)
        spt = f"{sp*100:.0f}%" if sp is not None else "-"
        return "| " + label + " | " + " | ".join(fmt.format(v) for v in vals) + f" | {spt} |"
    lines.append(f"Runs: {', '.join(names)}  (spread = (max-min)/median across runs)\n")
    lines.append("| metric | " + " | ".join(names) + " | spread |")
    lines.append("|---|" + "---|" * len(names) + "---|")
    lines.append(row("wall (s)", [r["time"]["wall"] for r in data]))
    lines.append(row("user CPU (s)", [r["time"]["user"] for r in data]))
    lines.append(row("sys CPU (s)", [r["time"]["sys"] for r in data]))
    lines.append(row("forced reflows (count)", [r["tr"]["forced_n"] for r in data], "{:.0f}"))
    lines.append(row("forced reflow cost (ms)", [r["tr"]["forced_ms"] for r in data]))
    lines.append(row("trace end (s, last event)", [r["tr"].get("last_us", 0) / 1e6 for r in data]))
    lines.append(row("requests (count)", [len(r["tr"]["reqs"]) for r in data], "{:.0f}"))
    lines.append(row("duplicate requests (count)", [r["dup_n"] for r in data], "{:.0f}"))
    lines.append(row("duplicate request time (ms)", [r["dup_ms"] for r in data]))

    # per-phase ledger (union of names, ordered by median ms)
    allp = collections.Counter()
    for r in data:
        for k, v in r["tr"]["phases"].items():
            allp[k] += v
    lines.append("\n### Phase ledger (MANUK_NET_TRACE `phase` lines, ms)\n")
    if not allp:
        lines.append("(no `phase` trace lines in these runs)")
    lines.append("| phase | " + " | ".join(names) + " | median | spread |")
    lines.append("|---|" + "---|" * len(names) + "---|---|")
    for k in sorted(allp, key=lambda k: -allp[k]):
        vals = [r["tr"]["phases"].get(k, 0.0) for r in data]
        lines.append(f"| {k} | " + " | ".join(f"{v:.0f}" for v in vals) +
                     f" | {statistics.median(vals):.0f} | {spread(vals)*100 if spread(vals) is not None else 0:.0f}% |")

    # span ledger
    alls = collections.Counter()
    for r in data:
        for k, v in r["tr"]["spans"].items():
            alls[k] += v
    lines.append("\n### Span ledger (trace kinds with a duration field, ms; count in brackets)\n")
    lines.append("| span | " + " | ".join(names) + " |")
    lines.append("|---|" + "---|" * len(names))
    for k in sorted(alls, key=lambda k: -alls[k]):
        cells = [f"{r['tr']['spans'].get(k,0):.0f} [{r['tr']['span_n'].get(k,0)}]" for r in data]
        lines.append(f"| {k} | " + " | ".join(cells) + " |")

    # duplicate fetches
    lines.append("\n### Duplicate fetches (top 5 URLs by repeat count, run 1)\n")
    lines.append("| repeats | url |")
    lines.append("|---|---|")
    for url, n in data[0]["dup_by"].most_common(5):
        lines.append(f"| {n} | {url[:160]} |")
    lines.append(f"\nUnique URLs per run: " + ", ".join(str(r["uniq"]) for r in data))

    js_names = set()
    for r in data:
        js_names |= set(r["js"])
    if js_names:
        lines.append("\n### Engine JS phases (stderr `phase`, ms)\n")
        lines.append("| js phase | " + " | ".join(names) + " |")
        lines.append("|---|" + "---|" * len(names))
        for k in sorted(js_names, key=lambda k: -max(r["js"].get(k, 0) for r in data)):
            lines.append(f"| {k} | " + " | ".join(f"{r['js'].get(k,0):.0f}" for r in data) + " |")

    # coverage: how much of the traced window the named spans explain
    lines.append("\n### Coverage of the traced window by named spans (union; overlaps counted once)\n")
    lines.append("| run | window (s) | covered (s) | covered | largest uncovered gaps (ms @ t=s) |")
    lines.append("|---|---|---|---|---|")
    covs = []
    for r in data:
        frac, win, gaps, _ = coverage(r["tr"])
        covs.append(frac)
        g = ", ".join(f"{ln/1000:.0f}@{st/1e6:.1f}" for st, ln in gaps[:4]) or "-"
        lines.append(f"| {os.path.basename(r['dir'])} | {win/1e6:.2f} | {frac*win/1e6:.2f} | {frac*100:.1f}% | {g} |")
        tsv.append(f"{os.path.basename(r['dir'])}\tspan_coverage_pct\t{frac*100:.1f}")
    for label, frac in zip(names, covs):
        if frac < COVERAGE_MIN and not a.owners:
            problems.append(f"coverage: {label} named spans cover {frac*100:.1f}% of the traced window < {COVERAGE_MIN*100:.0f}%")

    # owners of event-loop time (USABLE.0.a.b.b.a.a.a.a)
    lines.append("\n### Owners of event_loop_tick.js + event_loop_micro.js time (top 10 per run 1; ms)\n")
    owner_fracs = []
    for i, r in enumerate(data):
        loop_us, own, tagged = owner_ledger(os.path.join(r["dir"], "net.tsv"))
        frac = (tagged / loop_us) if loop_us else 0.0
        owner_fracs.append(frac)
        tsv.append(f"{os.path.basename(r['dir'])}\towner_covered_pct\t{frac*100:.1f}")
        if i == 0:
            lines.append("| ms | share of loop time | owner (kind: callback source) |")
            lines.append("|---|---|---|")
            for k, us in own.most_common(10):
                lines.append(f"| {us/1000:.0f} | {us/loop_us*100:.1f}% | {k[:200].replace('|', '/')} |" if loop_us else "")
        lines.append(f"\n{os.path.basename(r['dir'])}: loop eval {loop_us/1000:.0f} ms, owner-tagged {tagged/1000:.0f} ms = {frac*100:.1f}%, {len(own)} distinct owners")
        top10 = sum(us for _k, us in own.most_common(10))
        lines.append(f"{os.path.basename(r['dir'])}: top-10 owners cover {(top10/loop_us*100 if loop_us else 0):.1f}% of loop time")
        if (top10 / loop_us if loop_us else 0.0) < OWNER_MIN:
            problems.append(f"owners: {os.path.basename(r['dir'])} top-10 owners cover {(top10/loop_us*100 if loop_us else 0):.1f}% of event-loop time < {OWNER_MIN*100:.0f}%")

    # inner work behind the two generic owners (USABLE.0.a.b.b.a.a.a.a.a)
    lines.append("\n### Inner functions behind the two largest owners (stack samples, 1 ms; share of the owner's time)\n")
    for r in data:
        name = os.path.basename(r["dir"])
        _lu, own, _tg = owner_ledger(os.path.join(r["dir"], "net.tsv"))
        inner = inner_ledger(os.path.join(r["dir"], "net.tsv"), own)
        if not inner:
            problems.append(f"inner: {name} has no owners")
        for key, (us, n, topf) in inner.items():
            cov = sum(c for _f, c in topf) / n if n else 0.0
            lines.append(f"{name}: {key[:70]!r} {us/1000:.0f} ms, {n} samples, top-{INNER_N} inner functions cover {cov*100:.1f}%")
            for f_, c in topf:
                lines.append(f"  {c/n*100 if n else 0:5.1f}% ({us*c/n/1000:.0f} ms) {f_[:120]}")
            tsv.append(f"{name}\tinner_cover_pct\t{key[:40]}\t{cov*100:.1f}")
            if cov < INNER_MIN:
                problems.append(f"inner: {name} top-{INNER_N} inner functions of {key[:50]!r} cover {cov*100:.1f}% (< {INNER_MIN*100:.0f}%; {n} samples)")

    if a.owners:
        print("\n".join(l for l in lines if l))
        if len(data) < 3:
            problems.append(f"only {len(data)} runs; the gate needs 3")
        if problems:
            print("GATE RED:\n  " + "\n  ".join(problems), file=sys.stderr)
            return 1
        print(f"GATE GREEN (owners): {len(data)} runs, top-10 owners cover >= {OWNER_MIN*100:.0f}% of event-loop time ({', '.join(f'{f*100:.1f}%' for f in owner_fracs)} tagged)", file=sys.stderr)
        return 0

    # stability gate
    walls = [r["time"]["wall"] for r in data]
    refl = [r["tr"]["forced_ms"] for r in data]
    sw, sr = spread(walls), spread(refl)
    # The bar is on the wall, the forced-reflow total and the three named top costs. Duplicate-request ms is
    # printed but not gated: it is a sub-second cost outside the named top three.
    gated = [("wall", sw), ("forced-reflow ms", sr)]
    for k in TOP_SPANS:
        gated.append((f"span {k} ms", spread([r["tr"]["spans"].get(k, 0.0) for r in data])))
    for label, sp in gated:
        if sp is not None and sp >= SPREAD_MAX:
            problems.append(f"unstable: {label} spread {sp*100:.0f}% >= {SPREAD_MAX*100:.0f}%")
    sd = spread([r["dup_ms"] for r in data])
    if sd is not None:
        print(f"info (not gated): duplicate-request ms spread {sd*100:.0f}%", file=sys.stderr)
    if len(data) < 3:
        problems.append(f"only {len(data)} runs; the gate needs 3")

    text = "\n".join(lines) + "\n"
    print(text)
    if a.out:
        with open(a.out, "w") as f:
            f.write(text)
    if a.tsv:
        with open(a.tsv, "w") as f:
            f.write("\n".join(tsv) + "\n")
    if problems:
        print("GATE RED:\n  " + "\n  ".join(problems), file=sys.stderr)
        return 1
    print(f"GATE GREEN: {len(data)} runs, all traces are loads, spread < {SPREAD_MAX*100:.0f}% on wall, forced reflows and the top-3 spans, span coverage >= {COVERAGE_MIN*100:.0f}% ({', '.join(f'{c*100:.1f}%' for c in covs)})", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
