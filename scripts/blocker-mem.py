#!/usr/bin/env python3
"""blocker-mem (W7.H3.a.a.a gate): resident MB per tab the content blocker costs.

Renders the first --sites URLs of the human corpus with `render --gui-path`, blocker ON and OFF back to
back (order alternating, so live-site drift hits both arms alike). Per run: median RSS over sites for
each arm, delta = ON - OFF; a site counts only if both arms reported. Exit 1 if the median delta over
runs is above --max-delta (pre-registered: 5 MB)."""
import argparse, json, os, re, statistics, subprocess, sys, tempfile

def rss(binary, url, on, png):
    env = dict(os.environ, MANUK_CONTENT_BLOCK="1" if on else "0")
    try:
        p = subprocess.run([binary, "render", url, "-o", png, "--width", "1280", "--height", "720", "--gui-path"],
                           capture_output=True, text=True, timeout=60, env=env)
    except subprocess.TimeoutExpired:
        return None
    m = re.search(r"rss:\s+([\d.]+) MB", p.stdout)
    return float(m.group(1)) if p.returncode == 0 and m else None

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--manuk", default="target/release/manuk")
    ap.add_argument("--corpus", default="docs/sprint/w7/human-corpus.tsv")
    ap.add_argument("--sites", type=int, default=20)
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--max-delta", type=float, default=5.0)
    ap.add_argument("--out", default="target/blocker-mem.json")
    a = ap.parse_args()
    pin = os.environ.get("MANUK_CHROME_PIN") or open("docs/sprint/CHROME_PIN").read().strip()
    sites = [l.rstrip("\n").split("\t") for l in open(a.corpus)][1:][: a.sites]
    rows, deltas = [], []
    with tempfile.TemporaryDirectory() as tmp:
        for run in range(1, a.runs + 1):
            pairs = []
            for i, (sid, _, url) in enumerate(sites):
                v = {on: rss(a.manuk, url, on, f"{tmp}/x.png") for on in ((True, False) if (i + run) % 2 else (False, True))}
                rows.append(dict(run=run, id=sid, on=v[True], off=v[False], chrome_ver=pin))
                if v[True] is not None and v[False] is not None:
                    pairs.append((v[True], v[False]))
            if len(pairs) < len(sites) * 3 // 4:
                sys.exit(f"run {run}: only {len(pairs)}/{len(sites)} sites measured; no verdict")
            on, off = (statistics.median(p[k] for p in pairs) for k in (0, 1))
            paired = statistics.median(x - y for x, y in pairs)
            deltas.append(on - off)
            print(f"run {run}: n={len(pairs)} median ON {on:.1f} MB, OFF {off:.1f} MB, delta {on - off:+.1f} (paired median {paired:+.1f})", flush=True)
    json.dump(rows, open(a.out, "w"), indent=1)
    med = statistics.median(deltas)
    ok = med <= a.max_delta
    print(f"chrome_ver={pin} median delta {med:+.1f} MB (band {min(deltas):+.1f}..{max(deltas):+.1f}); bar <= {a.max_delta} MB: {'PASS' if ok else 'FAIL'}")
    sys.exit(0 if ok else 1)

if __name__ == "__main__":
    main()
