#!/usr/bin/env python3
"""W7.S3.b: per-page false-hide fraction of the injection shield over docs/sprint/w7/human-corpus.tsv.

false-hide fraction = words in extract-level withheld runs that Chrome paints (audit.py verdict VISIBLE,
unambiguous single match) / words in Chrome's document.body.innerText. Runs that are AMBIGUOUS/UNMATCHED/
UNVERIFIABLE are counted separately (not judged). A planted false-positive page (audit.py PLANTED_HTML) is
measured in every run: the detector must see it (fraction > 5%), else the whole run is RED.
Run: MANUK_CHROME_PIN=... /tmp/audit-venv/bin/python -I docs/sprint/w7/leak-human.py [--runs 3] [--mutate blind]
"""
import argparse, csv, functools, http.server, os, statistics, sys, tempfile, threading, time
HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
AUDIT = os.path.join(REPO, "docs", "sprint", "shield-audit")
sys.path.insert(0, AUDIT)
import audit  # noqa: E402
from playwright.sync_api import sync_playwright  # noqa: E402

THRESH = 0.05


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--mutate", choices=["blind"], default=None)
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--out", default=os.path.join(HERE, "leakage-human.tsv"))
    a = ap.parse_args()
    pin = os.environ.get("MANUK_CHROME_PIN") or sys.exit("refusing: MANUK_CHROME_PIN unset")
    ver = audit.sh([audit.CHROME, "--version"])
    if pin not in ver:
        sys.exit(f"refusing: chrome is '{ver}', pin {pin}")
    corpus = [r for r in csv.DictReader(open(os.path.join(HERE, "human-corpus.tsv")), delimiter="\t")]
    if a.limit:
        corpus = corpus[: a.limit]
    d = tempfile.mkdtemp(prefix="shield-plant-")
    open(os.path.join(d, "planted.html"), "w").write(audit.PLANTED_HTML)
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(
        http.server.SimpleHTTPRequestHandler, directory=d))
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    targets = [("planted", "planted", f"http://127.0.0.1:{srv.server_address[1]}/planted.html")]
    targets += [(r["id"], r["category"], r["url"]) for r in corpus]
    out = []
    with sync_playwright() as pw:
        br = pw.chromium.launch(executable_path=audit.CHROME, args=["--no-sandbox"])
        page = br.new_page(viewport=audit.VIEW)
        for run in range(1, a.runs + 1):
            for pid, cat, url in targets:
                open(os.path.join(REPO, ".git", "sprint-working"), "a").close(); os.utime(os.path.join(REPO, ".git", "sprint-working"))
                mcp = audit.Mcp()
                row = dict(chrome_ver=pin, run=run, id=pid, category=cat, url=url, status="ok", chrome_words="",
                           fh_words=0, fh_runs=0, fh_fraction="", unjudged_runs=0, observe_visible=0, reasons="", example="")
                try:
                    rows, s = audit.audit_page(mcp, page, url, "human", a.mutate)
                    words = page.evaluate("() => (document.body.innerText||'').split(/\\s+/).filter(Boolean).length")
                    vis = [r for r in rows if r["source"] == "extract" and r["verdict"] == "VISIBLE"]
                    row["chrome_words"] = words
                    row["fh_runs"] = len(vis)
                    row["fh_words"] = sum(int(r["chunk_words"]) for r in vis)
                    row["fh_fraction"] = f"{row['fh_words'] / words:.4f}" if words else ""
                    row["unjudged_runs"] = sum(1 for r in rows if r["source"] == "extract" and r["verdict"] in (
                        "AMBIGUOUS", "UNMATCHED") or (r["source"] == "extract" and r["verdict"].startswith("UNVERIFIABLE")))
                    row["observe_visible"] = sum(1 for r in rows if r["source"] == "observe" and r["verdict"] == "VISIBLE")
                    row["reasons"] = ";".join(sorted({r["reason"] for r in vis}))
                    row["example"] = (vis[0]["chunk"][:80] if vis else "").replace("\t", " ")
                except Exception as e:
                    row["status"] = f"ERROR {type(e).__name__}: {e}"[:160].replace("\t", " ").replace("\n", " ")
                mcp.close()
                print(run, pid, cat, row["status"], row["chrome_words"], row["fh_words"], row["fh_fraction"], url, flush=True)
                out.append(row)
        br.close()
    srv.shutdown()
    cols = list(out[0].keys())
    with open(a.out, "w", newline="") as fh:
        w = csv.DictWriter(fh, fieldnames=cols, delimiter="\t")
        w.writeheader(); w.writerows(out)
    # per-page band over runs
    by = {}
    for r in out:
        by.setdefault(r["id"], []).append(r)
    over, measured = [], 0
    planted_ok = False
    for pid, rs in by.items():
        fr = [float(r["fh_fraction"]) for r in rs if r["fh_fraction"] != ""]
        if not fr:
            continue
        if pid == "planted":
            planted_ok = min(fr) > THRESH
            print(f"planted: fractions {fr} detected={planted_ok}")
            continue
        measured += 1
        if max(fr) > THRESH:
            over.append((pid, rs[0]["url"], min(fr), statistics.median(fr), max(fr), rs[0]["reasons"]))
    print(f"pages measured (>=1 ok run, excl planted): {measured}; pages with any run > {THRESH:.0%}: {len(over)}")
    for o in over:
        print("OVER", o)
    ok = planted_ok and measured >= 40
    print("GATE " + ("GREEN" if ok else "RED"))
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
