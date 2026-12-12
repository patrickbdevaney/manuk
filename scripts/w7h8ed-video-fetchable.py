#!/usr/bin/env python3
"""W7.H8.e.a.d price: which progressive <video> movers are actually FETCHABLE in the pinned Chrome?

W7.H8.e priced a page as a mover when its DOM held a progressive <video src=...> (scripts/w7h8e-video-price.py).
That counted sources the browser never got: vimeo's player.vimeo.com/progressive_redirect URLs return 403 in pinned
Chrome, so h13 "moved" on bytes nobody could decode. This re-price adds the missing check:

  per run, headless pinned Chrome loads the page (--dump-dom, virtual-time budget) with --log-net-log; the net-log is
  the source of truth for the response to each media src. A <video> counts only if its src (after urljoin with the
  page URL, following <=5 redirects) got a 2xx response in THAT run's net-log. Any other outcome (403, 404, no request,
  blob: MSE, no src) counts as 'none'. A page moves iff >=1 fetchable progressive <video> in >=2 of --runs runs.

Pre-registered floor (docs/sprint/SUCCESS.md, owner terms): >=3 movers, else the gate is RED and the floor must be
re-stated by the owner. This script never edits SUCCESS.md and never tunes the page list.

  python3 scripts/w7h8ed-video-fetchable.py [--runs 3] [--pages h09,h13,...] [--out docs/sprint/w7/video-fetchable.tsv]
  python3 scripts/w7h8ed-video-fetchable.py --selftest           # local fixture: 2xx must count, 403 must not (RED control)
  python3 scripts/w7h8ed-video-fetchable.py --selftest --mutate  # counts 403 as fetchable: selftest must go RED
"""
import argparse, concurrent.futures as cf, functools, http.server, json, os, pathlib, re, subprocess, sys, tempfile
import threading
import urllib.parse

FLOOR = 3
VID = re.compile(r"<video\b(.*?)</video>", re.S | re.I)
SRC = re.compile(r"""\bsrc\s*=\s*["']([^"']*)["']""", re.I)
DEFAULT_CHROME = "/home/patrickd/.local/chrome-cft/bin/google-chrome"


MEDIA_TAG = re.compile(r"<(video|source)\b[^>]*>", re.I)


def srcs_in(dom):
    """Per <video>, its media candidates: its own src attr plus each <source src> child (never <track>).
    A <video> with no candidate yields None (-> 'none'). Returns one list of candidate srcs per <video>."""
    out = []
    for m in VID.finditer(dom or ""):
        cands = []
        for t in MEDIA_TAG.finditer(m.group(0)):
            sm = re.search(r"""\bsrc\s*=\s*["']([^"']*)["']""", t.group(0), re.I)
            if sm and sm.group(1).strip():
                cands.append(sm.group(1).strip())
        out.append(cands)
    return out


def netlog_index(path):
    """(url_by_source, status_by_source, location_by_source) from a Chrome net-log JSON."""
    text = open(path, encoding="utf-8", errors="replace").read()
    try:
        d = json.loads(text)
        events = d["events"]
        consts = d["constants"]
    except json.JSONDecodeError:
        # Chrome can be killed mid-write (--dump-dom exits first): the header and the one-event-per-line body
        # are still intact, so take what parses and drop the truncated tail.
        head, _, body = text.partition('\n"events"')  # the events key sits on its own line in Chrome's writer
        consts = json.loads(head.rstrip().rstrip(",") + "}")["constants"]
        events = []
        for line in body.splitlines()[1:]:
            line = line.strip().rstrip(",")
            if line.startswith("{"):
                try:
                    events.append(json.loads(line))
                except json.JSONDecodeError:
                    pass
    inv = {v: k for k, v in consts["logEventTypes"].items()}
    urls, status, loc = {}, {}, {}
    for e in events:
        n = inv.get(e["type"], "")
        sid = e["source"]["id"]
        p = e.get("params") or {}
        if n in ("REQUEST_ALIVE", "URL_REQUEST_START_JOB") and isinstance(p, dict) and p.get("url"):
            urls.setdefault(sid, p["url"])
        if n.endswith("READ_RESPONSE_HEADERS") and isinstance(p, dict) and p.get("headers"):
            first = p["headers"][0].split()
            if len(first) >= 2 and first[1].isdigit():
                status.setdefault(sid, int(first[1]))
                for h in p["headers"][1:]:
                    if h.lower().startswith("location:"):
                        loc.setdefault(sid, h.split(":", 1)[1].strip())
    return urls, status, loc


def status_of(url, idx, mutate=False, depth=0):
    """Final HTTP status for url in the net-log, following <=5 redirects. None = never requested / no response."""
    urls, status, loc = idx
    for sid, u in urls.items():
        if u != url or sid not in status:
            continue
        s = status[sid]
        if 300 <= s < 400 and sid in loc and depth < 5:
            return status_of(urllib_join(url, loc[sid]), idx, mutate, depth + 1)
        return s
    return None


def urllib_join(base, ref):
    return urllib.parse.urljoin(base, ref)


def fetchable(src, page_url, idx, mutate=False):
    """True iff the progressive src got a 2xx in this run (403 etc. -> False; --mutate also accepts 403)."""
    if src is None or src.startswith("blob:") or src.startswith("data:"):
        return False
    s = status_of(urllib_join(page_url, src), idx)
    if s is None:
        return False
    return 200 <= s < 300 or (mutate and s == 403)


def classify(dom, page_url, idx, mutate=False):
    """Per <video>: 'fetchable' if any media candidate got a 2xx in this run, else 'none' (mse/blob, no src,
    non-2xx, or never requested)."""
    out = []
    for cands in srcs_in(dom):
        ok = any(fetchable(c, page_url, idx, mutate) for c in cands)
        out.append("fetchable" if ok else "none")
    return out


def chrome_run(chrome, url, budget=10000, timeout=90):
    """Load url in pinned Chrome; return (dom or None, netlog index or None)."""
    d = tempfile.mkdtemp(prefix="w7h8ed-")
    log = os.path.join(d, "net.json")
    try:
        r = subprocess.run([chrome, "--headless=new", "--disable-gpu", "--mute-audio",
                            "--autoplay-policy=no-user-gesture-required", f"--virtual-time-budget={budget}",
                            f"--log-net-log={log}", "--dump-dom", url],
                           capture_output=True, text=True, timeout=timeout)
        dom = r.stdout
    except subprocess.TimeoutExpired:
        dom = None
    idx = netlog_index(log) if os.path.exists(log) else ({}, {}, {})
    for f in os.listdir(d):
        os.remove(os.path.join(d, f))
    os.rmdir(d)
    return dom, idx


class Quiet(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_GET(self):
        if self.path.startswith("/ok"):
            code, body = 200, b"\x00" * 2048
        else:
            code, body = 403, b"forbidden"
        if self.path.startswith("/page-"):
            code = 200
            body = self.server.pages[self.path].encode()
            self.send_response(code)
            self.send_header("Content-Type", "text/html")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        self.send_response(code)
        self.send_header("Content-Type", "video/mp4")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def selftest(chrome, mutate):
    pages = {"/page-fix": '<video src="/ok.mp4"></video><video src="/no.mp4"></video>'}
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Quiet)
    srv.pages = pages
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{srv.server_address[1]}"
    dom, idx = chrome_run(chrome, base + "/page-fix")
    srv.shutdown()
    got = classify(dom or "", base + "/page-fix", idx, mutate)
    ok = got == ["fetchable", "none"]
    print(f"selftest per-video={got} (expect ['fetchable','none'] = 2xx counts, 403 does not) -> {'GREEN' if ok else 'RED'}")
    return 0 if ok else 1


def run_page(chrome, pid, url, runs, mutate):
    rows = []
    for run in range(1, runs + 1):
        dom, idx = chrome_run(chrome, url)
        k = classify(dom or "", url, idx, mutate)
        rows.append((pid, url, run, int(dom is not None), len(k), k.count("fetchable"), k.count("none")))
    return rows


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--pages", default="", help="comma list of corpus ids (default: all of human-corpus.tsv)")
    ap.add_argument("--out", default="docs/sprint/w7/video-fetchable.tsv")
    ap.add_argument("--selftest", action="store_true")
    ap.add_argument("--mutate", action="store_true", help="count 403 as fetchable (selftest must go RED)")
    ap.add_argument("--jobs", type=int, default=4)
    a = ap.parse_args()
    chrome = os.environ.get("CHROME_BIN") or DEFAULT_CHROME
    pin = os.environ.get("MANUK_CHROME_PIN") or open("docs/sprint/CHROME_PIN").read().strip()
    if a.selftest:
        sys.exit(selftest(chrome, a.mutate))
    corpus = [l.rstrip("\n").split("\t") for l in open("docs/sprint/w7/human-corpus.tsv")][1:]
    want = set(x for x in a.pages.split(",") if x)
    corpus = [r for r in corpus if not want or r[0] in want]
    out = ["id\tcategory\turl\trun\tloaded\tvideos\tfetchable\tnone\tchrome_ver"]
    moved_runs = {}
    fn = functools.partial(run_page, chrome, runs=a.runs, mutate=a.mutate)
    with cf.ThreadPoolExecutor(max_workers=a.jobs) as ex:
        futs = [ex.submit(fn, pid, url) for pid, cat, url in corpus]
        cats = {pid: cat for pid, cat, url in corpus}
        for f in cf.as_completed(futs):
            for pid, url, run, loaded, n, fe, no in f.result():
                out.append(f"{pid}\t{cats[pid]}\t{url}\t{run}\t{loaded}\t{n}\t{fe}\t{no}\t{pin}")
                if fe:
                    moved_runs[pid] = moved_runs.get(pid, 0) + 1
    out.sort(key=lambda s: (s.split("\t")[0], s.split("\t")[3] if "\t" in s else ""))
    pathlib.Path(a.out).write_text("\n".join(out) + "\n")
    m = sorted(p for p, n in moved_runs.items() if n >= min(2, a.runs))
    print(f"fetchable movers (>=1 2xx progressive <video> in >=2/{a.runs} runs): {len(m)} {m}; floor {FLOOR} -> "
          f"{'MET' if len(m) >= FLOOR else 'UNDER FLOOR'}  chrome_ver={pin}")


if __name__ == "__main__":
    main()
