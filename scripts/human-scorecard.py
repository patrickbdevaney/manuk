#!/usr/bin/env python3
"""W7.H0 HUMAN-SCORECARD harness. One command: scripts/human-scorecard.py [--runs 3] [--limit N] [--out DIR]
Scores every site in docs/sprint/w7/human-corpus.tsv usable/degraded/broken by the FROZEN rubric below,
and measures scroll frame p95, cold start (process start -> PNG written), MB per tab, 3 runs -> bands.
Reference = headless Chrome pinned at $MANUK_CHROME_PIN (same viewport). Rubric thresholds are frozen in
docs/sprint/w7/HUMAN-SCORECARD.md BEFORE the first run; do not tune them to results."""
import argparse, os, re, subprocess, sys, time, json, statistics, hashlib
from PIL import Image

# ---- FROZEN RUBRIC (see HUMAN-SCORECARD.md) ----
W, H = 1280, 720
GRID = (64, 36)
USABLE_D = 25.0      # mean abs gray diff on 64x36 grid, engine vs Chrome ref
DEGRADED_D = 60.0
INK_LO, INK_HI = 0.5, 2.0   # engine ink fraction / ref ink fraction for 'usable'
BLANK_FRAC = 0.995   # >= this share of one colour = blank
TIMEOUT = 60
# Measurement-only (W7.H5.4.d): headless Chrome paints only 633 of its 720 window rows at --window-size=1280,720
# (the browser chrome eats 87 px). --ref-mode 720 asks for --window-size=1280,807 and crops the screenshot to 1280x720,
# so the reference has a fully painted 720 px viewport. The default ('frozen') is the rubric as written.
CHROME_UI_PX = 87
# ------------------------------------------------

def gray(im): return im.convert("L").resize(GRID, Image.BILINEAR)
def blank(im):
    px = im.convert("RGB").resize((160, 90)).getdata()
    from collections import Counter
    return Counter(px).most_common(1)[0][1] / len(px) >= BLANK_FRAC
def ink(im):
    g = im.convert("L").resize((320, 180)); d = list(g.getdata())
    bg = max(set(d), key=d.count)
    return sum(1 for v in d if abs(v - bg) > 24) / len(d)

def classify(eng_png, ref_png, err):
    if err: return "broken", f"engine:{err}", None
    e = Image.open(eng_png)
    if blank(e): return "broken", "engine-blank", None
    if not ref_png or not os.path.exists(ref_png) or blank(Image.open(ref_png)):
        return "noref", "no usable Chrome reference", None
    r = Image.open(ref_png)
    a, b = list(gray(e).getdata()), list(gray(r).getdata())
    D = sum(abs(x - y) for x, y in zip(a, b)) / len(a)
    ratio = ink(e) / max(ink(r), 1e-6)
    if D <= USABLE_D and INK_LO <= ratio <= INK_HI: c = "usable"
    elif D <= DEGRADED_D: c = "degraded"
    else: c = "broken"
    return c, f"D={D:.1f} ink_ratio={ratio:.2f}", D

REF_RETRIES = []  # (site id, "recovered" | "failed"): one retry per missing reference, logged to summary.txt

_ADHOSTS = None
def ad_hosts():
    """Hosts of the engine's pinned lists' plain `||host^` rules (network side of the human-view blocker)."""
    global _ADHOSTS
    if _ADHOSTS is None:
        _ADHOSTS = set()
        for f in ("easylist", "easyprivacy"):
            for l in open(f"engine/net/data/{f}.txt", errors="replace"):
                m = re.match(r"^\|\|([a-z0-9.-]+)\^(\$[a-z,~-]*)?$", l.strip())
                if m and "~" not in (m[2] or ""): _ADHOSTS.add(m[1])
    return _ADHOSTS

def blocked(host, hosts):
    parts = host.split(".")
    return any(".".join(parts[i:]) in hosts for i in range(len(parts) - 1))

def capture_ref_noads(chrome, url, ref):
    """Chrome 720 reference with ad hosts refused through CDP Fetch (same request-level refusal the engine does)."""
    import asyncio, base64, json as J, socket, tempfile, urllib.request, websockets
    from urllib.parse import urlparse
    hosts = ad_hosts()
    async def run():
        s = socket.socket(); s.bind(("127.0.0.1", 0)); port = s.getsockname()[1]; s.close()
        prof = tempfile.mkdtemp(prefix="hs-noads-")
        proc = subprocess.Popen([chrome, "--headless=new", "--disable-gpu", f"--window-size={W},{H + CHROME_UI_PX}", "--hide-scrollbars",
                                 f"--remote-debugging-port={port}", f"--user-data-dir={prof}", "about:blank"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            ws_url = None
            for _ in range(60):
                try:
                    ws_url = [t for t in J.load(urllib.request.urlopen(f"http://127.0.0.1:{port}/json")) if t["type"] == "page"][0]["webSocketDebuggerUrl"]; break
                except Exception: await asyncio.sleep(0.5)
            if not ws_url: return
            async with websockets.connect(ws_url, max_size=None) as ws:
                n = [0]
                async def call(m, **p):
                    n[0] += 1; i = n[0]; await ws.send(J.dumps(dict(id=i, method=m, params=p)))
                    while True:
                        r = J.loads(await ws.recv())
                        if r.get("id") == i: return r
                        await ev(r)
                async def ev(r):
                    if r.get("method") == "Fetch.requestPaused":
                        q = r["params"]; host = urlparse(q["request"]["url"]).hostname or ""
                        # page-initiated only; top-level navigation is never blocked (as in the engine)
                        top = q.get("resourceType") == "Document" and urlparse(q["request"]["url"]).geturl() == url
                        if not top and blocked(host, hosts):
                            n[0] += 1; await ws.send(J.dumps(dict(id=n[0], method="Fetch.failRequest", params=dict(requestId=q["requestId"], errorReason="BlockedByClient"))))
                        else:
                            n[0] += 1; await ws.send(J.dumps(dict(id=n[0], method="Fetch.continueRequest", params=dict(requestId=q["requestId"]))))
                await call("Page.enable"); await call("Fetch.enable", patterns=[dict(urlPattern="*")])
                await call("Emulation.setDeviceMetricsOverride", width=W, height=H, deviceScaleFactor=1, mobile=False)
                await ws.send(J.dumps(dict(id=9999, method="Page.navigate", params=dict(url=url))))
                end = time.time() + 12
                while time.time() < end:
                    try: await ev(J.loads(await asyncio.wait_for(ws.recv(), 0.5)))
                    except asyncio.TimeoutError: pass
                r = await call("Page.captureScreenshot", format="png")
                if "result" in r: open(ref, "wb").write(base64.b64decode(r["result"]["data"]))
        finally:
            proc.kill()
    try: asyncio.run(asyncio.wait_for(run(), 60))
    except Exception as e: print(f"noads capture failed: {e!r}", file=sys.stderr)

def capture_ref(chrome, url, ref, ref_mode):
    if ref_mode == "noads": return capture_ref_noads(chrome, url, ref)
    win_h = H if ref_mode == "frozen" else H + CHROME_UI_PX
    sh([chrome, "--headless=new", "--disable-gpu", f"--window-size={W},{win_h}", f"--screenshot={ref}", "--hide-scrollbars", "--virtual-time-budget=8000", url], 45)
    if ref_mode == "720" and os.path.exists(ref):
        Image.open(ref).convert("RGB").crop((0, 0, W, H)).save(ref)

def sh(cmd, timeout=TIMEOUT):
    t = time.time()
    try:
        p = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)
        return p.returncode, p.stdout, p.stderr, time.time() - t
    except subprocess.TimeoutExpired:
        return 124, "", "timeout", time.time() - t

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=3); ap.add_argument("--limit", type=int)
    ap.add_argument("--out", default="target/human-scorecard"); ap.add_argument("--corpus", default="docs/sprint/w7/human-corpus.tsv")
    ap.add_argument("--manuk", default="target/release/manuk"); ap.add_argument("--engine-arg", default=None, help="test hook: replace the engine binary to prove the gate can go red")
    ap.add_argument("--ref-mode", choices=("frozen", "720", "noads"), default="frozen", help="frozen = --window-size=1280,720 (rubric as written); 720 = fully painted 720 px reference (measurement only); noads = 720 reference whose Chrome refuses the engine's EasyList/EasyPrivacy ||host^ network rules (measurement only, W7.H1.a.a.b.a)")
    ap.add_argument("--ref-retry", action="store_true", help="W7.H5.4.d.a: retry a reference capture once when Chrome writes no PNG (logged; off = legacy behaviour)")
    a = ap.parse_args()
    os.makedirs(a.out, exist_ok=True)
    pin = os.environ.get("MANUK_CHROME_PIN") or open("docs/sprint/CHROME_PIN").read().strip()
    chrome = os.environ.get("CHROME_BIN", "google-chrome")
    sites = [l.rstrip("\n").split("\t") for l in open(a.corpus)][1:]
    if a.limit: sites = sites[:a.limit]
    rows = []
    for sid, cat, url in sites:
        ref = f"{a.out}/{sid}.ref.png"
        if not os.path.exists(ref):
            capture_ref(chrome, url, ref, a.ref_mode)
            # W7.H5.4.d.a: Chrome sometimes writes no PNG (~13% of captures; a retry succeeds in 13-16 s). Without
            # --ref-retry that site is scored noref; with it, one retry is made and logged in REF_RETRIES.
            if a.ref_retry and not os.path.exists(ref):
                capture_ref(chrome, url, ref, a.ref_mode)
                ok = os.path.exists(ref)
                REF_RETRIES.append((sid, "recovered" if ok else "failed"))
                print(f"{sid} ref-retry: {'recovered' if ok else 'failed'} (no reference after first capture)", flush=True)
        for run in range(1, a.runs + 1):
            png = f"{a.out}/{sid}.r{run}.png"
            if os.path.exists(png): os.remove(png)
            rc, out, err, wall = sh([a.manuk, "render", url, "-o", png, "--width", str(W), "--height", str(H)] + ([] if os.environ.get("HUMAN_SCORECARD_LEGACY_RENDER") else ["--gui-path"]))
            e = None if rc == 0 and os.path.exists(png) else ("timeout" if rc == 124 else f"rc={rc}")
            rss = (re.search(r"rss:\s+([\d.]+) MB", out) or [None, None])[1]
            cls, why, D = classify(png, ref, e)
            fp95 = None
            if e is None:
                rc2, o2, _, _ = sh([a.manuk, "frame-bench", url, "--width", str(W)])
                m = re.search(r"p95_ms=([\d.]+)", o2)
                fp95 = float(m.group(1)) if m else None
            rows.append(dict(id=sid, cat=cat, url=url, run=run, cls=cls, why=why, cold_s=round(wall, 2),
                             rss_mb=float(rss) if rss else None, p95_ms=fp95, chrome_ver=pin))
            print(f"{sid} r{run} {cat:14s} {cls:8s} {why} cold={wall:.1f}s rss={rss} p95={fp95}", flush=True)
    json.dump(rows, open(f"{a.out}/rows.json", "w"), indent=1)
    json.dump({"ref_mode": a.ref_mode}, open(f"{a.out}/ref_mode.json", "w"))
    summarize(rows, a.runs, pin, a.out)

def band(v): v = [x for x in v if x is not None]; return (min(v), max(v)) if v else (None, None)

def summarize(rows, runs, pin, out):
    L = [f"chrome_ver={pin} runs={runs} sites={len({r['id'] for r in rows})}", ""]
    per = {}
    for r in range(1, runs + 1):
        rr = [x for x in rows if x["run"] == r]; scored = [x for x in rr if x["cls"] != "noref"]
        n = len(scored) or 1
        per[r] = {c: 100.0 * sum(1 for x in scored if x["cls"] == c) / n for c in ("usable", "degraded", "broken")}
        per[r]["noref"] = len(rr) - len(scored); per[r]["n"] = len(scored)
    for c in ("usable", "degraded", "broken"):
        lo, hi = band([per[r][c] for r in per]); L.append(f"overall {c}%: {lo:.1f}-{hi:.1f}")
    L.append(f"scored sites per run: {[per[r]['n'] for r in per]}; no-reference sites: {[per[r]['noref'] for r in per]}")
    L.append("\ncategory usable% (min-max over runs) | n")
    for cat in sorted({x["cat"] for x in rows}):
        vals = []
        for r in range(1, runs + 1):
            s = [x for x in rows if x["run"] == r and x["cat"] == cat and x["cls"] != "noref"]
            if s: vals.append(100.0 * sum(1 for x in s if x["cls"] == "usable") / len(s))
        lo, hi = band(vals); L.append(f"{cat:14s} {('%.0f-%.0f' % (lo, hi)) if lo is not None else 'n/a'} | {len(s) if vals else 0}")
    def med_run(key, run):
        v = [x[key] for x in rows if x["run"] == run and x[key] is not None]; return v
    L.append("\nmetric bands (min-max over runs of the per-run statistic)")
    for key, label, stat in (("p95_ms", "scroll frame p95 ms (median site)", statistics.median), ("cold_s", "cold start s, process->PNG (median site)", statistics.median), ("rss_mb", "MB per tab (median site)", statistics.median)):
        vals = [stat(med_run(key, r)) for r in range(1, runs + 1) if med_run(key, r)]
        lo, hi = band(vals); L.append(f"{label}: {lo}-{hi}")
    p95s = [x["p95_ms"] for x in rows if x["p95_ms"] is not None]
    if p95s: L.append(f"scroll frame p95 ms (worst site, all runs): {max(p95s)}")
    if REF_RETRIES:
        rec = sum(1 for _, st in REF_RETRIES if st == "recovered")
        L.append(f"reference retries: {len(REF_RETRIES)} attempted, {rec} recovered; " + ", ".join(f"{s}={st}" for s, st in REF_RETRIES))
    txt = "\n".join(L); print("\n" + txt)
    open(f"{out}/summary.txt", "w").write(txt + "\n")

if __name__ == "__main__": main()
