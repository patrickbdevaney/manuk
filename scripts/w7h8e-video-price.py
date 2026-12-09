#!/usr/bin/env python3
"""W7.H8.e price: how many human-corpus pages would a progressive (non-MSE) OS video decoder move?

For every page in docs/sprint/w7/human-corpus.tsv, headless Chrome (pinned, $MANUK_CHROME_PIN) loads the page with a
virtual-time budget and dumps the DOM. Each <video> is classified by where its bytes come from:
  progressive  src / <source src> is an http(s) or relative URL  -> an OS decoder lever could play it
  mse          src is blob: (MediaSource / ManagedMediaSource)  -> needs MSE (W7.H8.d), this lever does nothing
  none         no src yet (player not started / lazy)           -> not countable as moved
A page "moves" iff it has >= 1 progressive <video>. Owner policy 2026-12-01: human levers price first, floor 3 sites.

  python3 scripts/w7h8e-video-price.py [--runs 3] [--out docs/sprint/w7/video-price.tsv]
  python3 scripts/w7h8e-video-price.py --selftest   # must go RED when the classifier is broken (--mutate)
"""
import argparse, os, re, subprocess, sys, tempfile, pathlib

FLOOR = 3
VID = re.compile(r"<video\b(.*?)</video>", re.S | re.I)
SRC = re.compile(r"""\bsrc\s*=\s*["']([^"']*)["']""", re.I)


def classify(dom, mutate=False):
    kinds = []
    for m in VID.finditer(dom):
        srcs = [s for s in SRC.findall(m.group(0)) if s.strip()]
        if not srcs:
            kinds.append("none")
        elif any(s.startswith("blob:") for s in srcs) and not mutate:
            kinds.append("mse")
        else:
            kinds.append("progressive")
    return kinds


def dump(url, chrome, budget=10000):
    try:
        r = subprocess.run([chrome, "--headless=new", "--disable-gpu", "--mute-audio", "--autoplay-policy=no-user-gesture-required",
                            f"--virtual-time-budget={budget}", "--dump-dom", url],
                           capture_output=True, text=True, timeout=60)
        return r.stdout
    except subprocess.TimeoutExpired:
        return None


def selftest(chrome, mutate):
    d = pathlib.Path(tempfile.mkdtemp())
    (d / "prog.html").write_text('<video src="clip.mp4"></video><video><source src="b.webm"></video>')
    (d / "mse.html").write_text('<video id=v></video><script>var ms=new MediaSource();'
                                'document.getElementById("v").src=URL.createObjectURL(ms);</script>')
    p = classify(dump((d / "prog.html").as_uri(), chrome) or "", mutate)
    m = classify(dump((d / "mse.html").as_uri(), chrome) or "", mutate)
    ok = p == ["progressive", "progressive"] and m == ["mse"]
    print(f"selftest prog={p} mse={m} -> {'GREEN' if ok else 'RED'}")
    return 0 if ok else 1


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--out", default="docs/sprint/w7/video-price.tsv")
    ap.add_argument("--selftest", action="store_true")
    ap.add_argument("--mutate", action="store_true", help="break the blob:->mse rule (selftest must go RED)")
    a = ap.parse_args()
    chrome = os.environ.get("CHROME_BIN", "google-chrome")
    pin = os.environ.get("MANUK_CHROME_PIN") or open("docs/sprint/CHROME_PIN").read().strip()
    if a.selftest:
        sys.exit(selftest(chrome, a.mutate))
    rows = [l.rstrip("\n").split("\t") for l in open("docs/sprint/w7/human-corpus.tsv")][1:]
    out = ["id\tcategory\turl\trun\tloaded\tvideos\tprogressive\tmse\tnone\tchrome_ver"]
    moved = {}
    for run in range(1, a.runs + 1):
        for pid, cat, url in rows:
            dom = dump(url, chrome)
            k = classify(dom or "")
            out.append(f"{pid}\t{cat}\t{url}\t{run}\t{int(bool(dom))}\t{len(k)}\t{k.count('progressive')}\t"
                       f"{k.count('mse')}\t{k.count('none')}\t{pin}")
            print(out[-1], flush=True)
            if k.count("progressive"):
                moved.setdefault(pid, 0)
                moved[pid] += 1
    open(a.out, "w").write("\n".join(out) + "\n")
    # a page counts as moved if it shows a progressive <video> in >= 2 of the runs
    m = sorted(p for p, n in moved.items() if n >= min(2, a.runs))
    print(f"moved pages (progressive <video> in >=2/{a.runs} runs): {len(m)} {m}; floor {FLOOR} -> "
          f"{'PRICED IN' if len(m) >= FLOOR else 'UNDER FLOOR'}  chrome_ver={pin}")


if __name__ == "__main__":
    main()
