#!/usr/bin/env python3
"""W7.H6 HUMAN-UX matrix runner. One command: python3 scripts/human-ux.py [--no-measure] [--runs 3] [--sites 6]
Scoring + targets are FROZEN in docs/sprint/w7/HUMAN-UX.md (written before the first run). 'code' rows are static evidence
(max score 'works'); 'num' rows compare manuk vs the Chrome pin measured on the same box (matches/beats possible)."""
import argparse, glob, os, re, statistics, subprocess, sys, time, json
import psutil

RUBRIC_PATH = "docs/sprint/w7/HUMAN-UX.md"
# (id, reach, [(glob, regex), ...] all must match)  -- kind 'code'
CODE = [
 ("tabs", "matchable", [("shell/src/tab.rs", r"struct\s+Tab")]),
 ("omnibox-suggest", "matchable", [("shell/src/*.rs", r"(?i)suggest")]),
 ("history", "matchable", [("shell/src/*.rs", r"(?i)history")]),
 ("bookmarks", "matchable", [("shell/src/*.rs", r"(?i)bookmark")]),
 ("session-restore", "matchable", [("shell/src/session.rs", r"(?i)restore|session")]),
 ("downloads", "matchable", [("shell/src/*.rs", r"(?i)download")]),
 ("find", "matchable", [("shell/src/find.rs", r"(?i)find")]),
 ("zoom", "matchable", [("shell/src/*.rs", r"(?i)zoom")]),
 ("hidpi", "matchable", [("shell/src/gui.rs", r"scale_factor|ScaleFactorChanged")]),
 ("dark-mode", "matchable", [("engine/paint/src/lib.rs", r"(?i)dark|prefers-color-scheme"), ("engine/page/tests/g_media_conditional.rs", r"(?i)color-scheme")]),
 ("ime", "long-tail", [("shell/src/gui.rs", r"WindowEvent::Ime|Ime::Commit")]),
 ("spellcheck", "long-tail", [("shell/src/*.rs", r"(?i)spellcheck|hunspell")]),
 ("autofill", "long-tail", [("shell/src/*.rs", r"(?i)autofill")]),
 ("password-mgr", "long-tail", [("shell/src/*.rs", r"(?i)password.*(store|vault|fill)|credential")]),
 ("video", "matchable", [("shell/src/media.rs", r"(?i)video|decode")]),
 ("audio", "matchable", [("shell/src/audio.rs", r"(?i)cpal")]),
 ("pdf", "long-tail", [("shell/src/*.rs", r"(?i)pdf.*(view|render)|PdfViewer")]),
 ("print", "long-tail", [("shell/src/*.rs", r"(?i)print_to_pdf|\"print\"|printpdf")]),
 ("crash-isolation", "matchable", [("shell/src/*.rs", r"(?i)process.per.tab|spawn.*renderer|renderer_process")]),
 ("blocking", "beatable", [("engine/net/src/blocker.rs", r"(?i)filter|rule"), ("engine/net/data/easyprivacy.txt", r".")]),
 ("a11y", "beatable", [("engine/a11y/src/lib.rs", r"(?i)accesskit"), ("shell/src/gui.rs", r"(?i)accesskit|a11y")]),
 ("agent-consent", "beatable", [("shell/src/*.rs", r"(?i)grant|consent")]),
 ("extensions", "long-tail", [("shell/src/*.rs", r"(?i)extension_host|webextension|chrome\.runtime")]),
 ("sync", "long-tail", [("shell/src/*.rs", r"(?i)account.sync|sync_service")]),
]
# W7.H9.d: text-edit and clipboard are behaviour probes now (were presence rows capped at 'works').
# Each runs the same keystroke script on manuk (`manuk textedit-probe`, shell/src/text_probe.rs) and on the Chrome pin
# (scripts/ux-probe-textedit-chrome.mjs). The expectation is fixed here, before results; a row is matches-Chrome only
# when manuk AND Chrome both meet it and agree, works when only Chrome-independent manuk meets it, else missing.
TEXTEDIT_EXPECT = {"edit_value": "hello world ag", "edit_sel": [14, 14], "paste_value": "XPASTEDY", "copy_writes": ["Hello"]}
TEXTEDIT_ROWS = [
 ("text-edit", ["edit_value", "edit_sel"], "matchable", "select-all + type 'hello world again' in <input>, Backspace x3; value and caret"),
 ("clipboard", ["paste_value", "copy_writes"], "matchable", "Ctrl+V into <input> at caret with clipboard 'PASTED'; Ctrl+C copies selection 'Hello'"),
]
UNMEAS = [("input-latency", "matchable"), ("warm-start", "beatable")]  # kept for the no-probe fallback

def code_score(pats):
    for g, rx in pats:
        files = glob.glob(g)
        if not files: return "missing", f"no file {g}"
        if not any(re.search(rx, open(f, errors="ignore").read()) for f in files):
            return "missing", f"/{rx}/ not in {g}"
    return "works", "present: " + "; ".join(g for g, _ in pats)

def tree_rss(p):
    try:
        ps = [p] + p.children(recursive=True); return sum(x.memory_info().rss for x in ps if x.is_running()) / 1e6
    except psutil.Error: return 0.0

def run_peak(cmd, to=60):
    t = time.time(); p = psutil.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL); peak = 0.0
    while p.poll() is None and time.time() - t < to:
        peak = max(peak, tree_rss(p)); time.sleep(0.05)
    if p.poll() is None:
        for c in p.children(recursive=True): c.kill()
        p.kill()
    return time.time() - t, peak

def measure(a):
    sites = [l.rstrip("\n").split("\t") for l in open("docs/sprint/w7/human-corpus.tsv")][1:]
    step = max(1, len(sites) // a.sites); sites = sites[::step][:a.sites]
    chrome = os.environ.get("CHROME_BIN", "google-chrome"); os.makedirs("target/human-ux", exist_ok=True)
    cw, cm, ew, em = [], [], [], []
    for sid, _, url in sites:
        for r in range(a.runs):
            w, m = run_peak([chrome, "--headless=new", "--disable-gpu", "--window-size=1280,720", f"--screenshot=target/human-ux/c.png", "--hide-scrollbars", "--virtual-time-budget=8000", url]); cw.append(w); cm.append(m)
            w, m = run_peak([a.manuk, "render", url, "-o", "target/human-ux/e.png", "--width", "1280", "--height", "720", "--gui-path"]); ew.append(w); em.append(m)
    res = dict(chrome_cold=statistics.median(cw), chrome_mb=statistics.median(cm), manuk_cold=statistics.median(ew), manuk_mb=statistics.median(em), n=len(cw), sites=[s[0] for s in sites])
    json.dump(res, open("target/human-ux/measure.json", "w")); return res

def probe(a):
    """W7.H6.4: input-latency (key -> next frame, p95) and warm-start (second tab) on manuk and the Chrome pin.
    manuk runs one page per process (a second JS page on one thread does not run its handlers), so each run is its own
    process. Output lines are parsed by key=value; the paint crate's own stdout debug lines are ignored."""
    def kv(text):
        return {k: float(v) for k, v in re.findall(r"(\w+)=([\d.]+)", text)}
    inp, warm = [], []
    for _ in range(a.runs):
        r = subprocess.run([a.manuk, "input-bench", "--presses", str(a.presses)], capture_output=True, text=True)
        if r.returncode != 0: return {"error": "input-bench exit %d: %s" % (r.returncode, r.stderr[-300:])}
        inp.append(kv(r.stdout)["input_p95_ms"])
        heavy = "file://" + os.path.abspath("tests/fixtures/scroll/heavy.html")
        r = subprocess.run([a.manuk, "warm-bench", heavy, heavy], capture_output=True, text=True)
        if r.returncode != 0: return {"error": "warm-bench exit %d: %s" % (r.returncode, r.stderr[-300:])}
        warm.append(kv(r.stdout))
    c = subprocess.run(["node", "scripts/ux-probe-chrome.mjs", str(a.runs), str(a.presses)], capture_output=True, text=True)
    if c.returncode != 0: return {"error": "chrome arm exit %d: %s" % (c.returncode, c.stderr[-300:])}
    import json as _j
    ch = _j.loads(c.stdout.strip().splitlines()[-1])
    os.makedirs("target/human-ux", exist_ok=True)
    res = dict(manuk_input_p95=inp, manuk_first_tab=[w["first_tab_ms"] for w in warm], manuk_second_tab=[w["second_tab_ms"] for w in warm], chrome=ch)
    assert len(ch["first_tab_ms"]) == a.runs and len(res["manuk_second_tab"]) == a.runs
    json.dump(res, open("target/human-ux/probe.json", "w"))
    return res

def textedit_probe(a):
    """Runs the manuk and Chrome arms a.runs times each; returns {"manuk": [...], "chrome": [...]} or {"error": ...}."""
    mans, chs = [], []
    for _ in range(a.runs):
        r = subprocess.run([a.manuk, "textedit-probe"], capture_output=True, text=True)
        if r.returncode != 0: return {"error": "textedit-probe exit %d: %s" % (r.returncode, r.stderr[-300:])}
        mans.append(json.loads(r.stdout.strip().splitlines()[-1]))
        c = subprocess.run(["node", "scripts/ux-probe-textedit-chrome.mjs"], capture_output=True, text=True)
        if c.returncode != 0: return {"error": "textedit chrome arm exit %d: %s" % (c.returncode, c.stderr[-300:])}
        chs.append(json.loads(c.stdout.strip().splitlines()[-1]))
    res = {"manuk": mans, "chrome": chs}
    os.makedirs("target/human-ux", exist_ok=True); json.dump(res, open("target/human-ux/textedit.json", "w"))
    return res

def textedit_rows(tp, pin):
    out = []
    n = len(tp["manuk"])
    for rid, keys, reach, desc in TEXTEDIT_ROWS:
        exp = {k: TEXTEDIT_EXPECT[k] for k in keys}
        m_ok = [all(r[k] == exp[k] for k in keys) for r in tp["manuk"]]
        c_ok = [all(r[k] == exp[k] for k in keys) for r in tp["chrome"]]
        parity = all(all(mr[k] == cr[k] for k in keys) for mr, cr in zip(tp["manuk"], tp["chrome"]))
        if all(m_ok) and all(c_ok) and parity: score = "matches-Chrome"
        elif all(m_ok): score = "works"
        else: score = "missing"
        seen = {k: tp["manuk"][0][k] for k in keys}
        out.append((rid, "probe", reach, score,
                    f"{desc}; manuk pass {sum(m_ok)}/{n} saw {json.dumps(seen)}; chrome pass {sum(c_ok)}/{n}; "
                    f"expected {json.dumps(exp)}; runs={n} chrome_ver={pin}"))
    return out

def cmp_row(mine, ref, lower_better=True):
    r = mine / ref
    if lower_better:
        return "beats-Chrome" if r <= 0.8 else ("matches-Chrome" if r <= 1.2 else "works")
    return "beats-Chrome" if r >= 1.2 else ("matches-Chrome" if r >= 0.8 else "works")

def main():
    ap = argparse.ArgumentParser(); ap.add_argument("--runs", type=int, default=3); ap.add_argument("--sites", type=int, default=6)
    ap.add_argument("--no-measure", action="store_true"); ap.add_argument("--manuk", default="target/release/manuk")
    ap.add_argument("--h1", default="docs/sprint/w7/HUMAN-SCORECARD-H1.txt")
    ap.add_argument("--presses", type=int, default=60)
    a = ap.parse_args()
    pin = os.environ.get("MANUK_CHROME_PIN") or open("docs/sprint/CHROME_PIN").read().strip()
    rows = []
    for rid, reach, pats in CODE:
        s, why = code_score(pats); rows.append((rid, "code", reach, s, why))
    # W7.H6.5: crash-isolation is a behaviour row when measuring (the code regex stays the --no-measure fallback): the
    # shell's two isolated tabs survive a SIGKILLed and a SIGSTOPped (hung) renderer — scripts/w7h65-gate.sh.
    # Rubric target unchanged ('works', HUMAN-UX.md); the check only got stricter.
    ci = None
    if not a.no_measure:
        g = subprocess.run(["bash", "scripts/w7h65-gate.sh", a.manuk], capture_output=True, text=True)
        ci = {"pass": "CRASH_ISOLATION=pass" in g.stdout, "fails": [l[5:] for l in g.stdout.splitlines() if l.startswith("FAIL ")],
              "hang": re.search(r"hang_wait_ms=(\d+)", g.stdout)}
        os.makedirs("target/human-ux", exist_ok=True)
        json.dump({"pass": ci["pass"], "fails": ci["fails"], "hang_ms": ci["hang"][1] if ci["hang"] else None}, open("target/human-ux/crash.json", "w"))
    elif os.path.exists("target/human-ux/crash.json"):
        j = json.load(open("target/human-ux/crash.json")); ci = {"pass": j["pass"], "fails": j["fails"], "hang": None, "hang_ms": j.get("hang_ms")}
    if ci is not None:
        hm = ci["hang"][1] if ci.get("hang") else ci.get("hang_ms")
        rows = [r for r in rows if r[0] != "crash-isolation"]
        rows.append(("crash-isolation", "probe", "matchable", "works" if ci["pass"] else "missing",
                     ("2 isolated tabs: SIGKILL + SIGSTOP(hung, %s ms to crash page) of A's renderer, B unchanged, reload respawns (scripts/w7h65-gate.sh)" % hm)
                     if ci["pass"] else "w7h65-gate FAIL: " + "; ".join(ci["fails"])[:300]))
    pr = None
    if not a.no_measure: pr = probe(a)
    elif os.path.exists("target/human-ux/probe.json"): pr = json.load(open("target/human-ux/probe.json"))
    def med(v): return statistics.median(v)
    def spread(v): return f"{min(v):.1f}-{max(v):.1f}"
    if pr and "error" not in pr:
        ev = f"runs={len(pr['manuk_input_p95'])} chrome_ver={pin}"
        mi, ci = pr["manuk_input_p95"], pr["chrome"]["input_p95_ms"]
        ok = med(mi) <= 50
        # W7.H6.4.c: both arms end at the first screen update for the keypress (manuk: dispatch + CPU raster of the
        # changed frame; Chrome: first CDP screencast frame after the keydown, pixels included, no rAF/vsync proxy).
        # Screencast adds a JPEG encode Chrome-side only, so the comparison is biased against Chrome.
        rows.append(("input-latency", "probe", "matchable", cmp_row(med(mi), med(ci)),
                     f"key->first screen update p95 manuk {spread(mi)} ms vs chrome-screencast {spread(ci)} ms (same endpoint; lower better, matches<=1.2x, beats<=0.8x); {ev} (target p95<=50 ms: {'MET' if ok else 'UNMET'})"))
        mw, mf = pr["manuk_second_tab"], pr["manuk_first_tab"]
        cw, cf = pr["chrome"]["second_tab_ms"], pr["chrome"]["first_tab_ms"]
        ok2 = med(mw) <= 0.5 * med(mf)
        rows.append(("warm-start", "probe", "beatable", "works" if not ok2 else cmp_row(med(mw), med(cw)),
                     f"same page (heavy.html) second tab: manuk {spread(mw)} ms warm vs {spread(mf)} ms cold; chrome {spread(cw)} ms warm vs {spread(cf)} ms cold; {ev} (target warm <=0.5x cold: {'MET' if ok2 else 'UNMET'})"))
    else:
        why = pr["error"] if pr else "run without --no-measure"
        for rid, reach in UNMEAS: rows.append((rid, "probe", reach, "missing" if pr else "unmeasured", why))
    tp = None
    if not a.no_measure: tp = textedit_probe(a)
    elif os.path.exists("target/human-ux/textedit.json"): tp = json.load(open("target/human-ux/textedit.json"))
    if tp and "error" not in tp: rows.extend(textedit_rows(tp, pin))
    else:
        why = tp["error"] if tp else "run without --no-measure"
        for rid, _, reach, _ in TEXTEDIT_ROWS: rows.append((rid, "probe", reach, "missing" if tp else "unmeasured", why))
    rows.append(("drm", "none", "not-reachable", "missing", "no Widevine (constitution I7)"))
    h1 = open(a.h1).read()
    def band(rx):
        m = re.search(rx + r":\s*([\d.]+)-([\d.]+)", h1); return (float(m[1]), float(m[2])) if m else None
    u = band(r"overall usable%"); b = band(r"overall broken%"); d = band(r"overall degraded%")
    ok = u and b and d and u[0] >= 60 and b[1] <= 10 and d[1] <= 25
    rows.append(("visual-fidelity", "num", "long-tail", "works" if ok else "missing" if (u and u[1] < 30) else "works", f"usable {u} broken {b} degraded {d} (target usable>=60 broken<=10 degraded<=25) {'MET' if ok else 'UNMET'}"))
    sp = band(r"scroll frame p95 ms \(median site\)"); sw = re.search(r"worst site, all runs\): ([\d.]+)", h1)
    sp_ok = sp and sp[1] <= 16.7 and sw and float(sw[1]) <= 33
    rows.append(("scroll-smooth", "num", "matchable", "works" if not sp_ok else "matches-Chrome", f"median-site p95 {sp} ms, worst {sw[1] if sw else None} ms (target <=16.7 / <=33)"))
    m = None
    if a.no_measure and os.path.exists("target/human-ux/measure.json"): m = json.load(open("target/human-ux/measure.json"))
    elif not a.no_measure: m = measure(a)
    if m:
        ev = f"n={m['n']} sites={m['sites']} chrome_ver={pin}"
        rows.append(("cold-start", "num", "beatable", cmp_row(m["manuk_cold"], m["chrome_cold"]), f"manuk {m['manuk_cold']:.2f}s vs chrome {m['chrome_cold']:.2f}s; {ev} (target <=Chrome)"))
        r = m["manuk_mb"] / m["chrome_mb"]
        rows.append(("mb-per-tab", "num", "beatable", "beats-Chrome" if r <= 0.5 else cmp_row(m["manuk_mb"], m["chrome_mb"]), f"manuk {m['manuk_mb']:.0f}MB vs chrome tree {m['chrome_mb']:.0f}MB ratio {r:.2f}; {ev} (target <=0.5x)"))
    else:
        for rid, reach in (("cold-start", "beatable"), ("mb-per-tab", "beatable")): rows.append((rid, "num", reach, "unmeasured", "run without --no-measure"))
    os.makedirs("target/human-ux", exist_ok=True)
    with open("target/human-ux/rows.tsv", "w") as f:
        f.write("id\tkind\treach\tscore\tevidence\tchrome_ver\n")
        for r in rows: f.write("\t".join(r) + f"\t{pin}\n")
    for r in rows: print(f"{r[0]:16s} {r[2]:13s} {r[3]:15s} {r[4]}")
    from collections import Counter
    print("\nscores:", dict(Counter(r[3] for r in rows)), "chrome_ver=" + pin)
main()
