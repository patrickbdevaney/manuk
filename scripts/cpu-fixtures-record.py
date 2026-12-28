#!/usr/bin/env python3
"""PEAK.1.4: record the cpu-profile pages into local fixtures so timing runs do not depend on the network.

usage: cpu-fixtures-record.py [--root target/cpu-fixtures] [--manifest docs/perf/cpu-fixtures.tsv]

For every URL in cpu-profile.py's list (10 baseline + 5 heavy) it runs `wget -p -k -E -H` into
<root>/pNN/, finds the saved main document, and writes one manifest row per page:
    origin_url <TAB> local_rel (relative to <root>, '' if not recorded) <TAB> status
status is `ok` (main document saved), or `unrecorded: <why>` (wget got no document). The fixture tree itself is
NOT committed (puentedemando alone is 28 MB); the manifest and the baseline band are.
"""
import argparse, importlib.util, os, shutil, subprocess, sys, urllib.parse

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
UA = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/145.0 Safari/537.36"


def pages():
    spec = importlib.util.spec_from_file_location("cpu_profile", os.path.join(ROOT, "scripts", "cpu-profile.py"))
    m = importlib.util.module_from_spec(spec); spec.loader.exec_module(m)
    return m.urls()


def main_doc(d, url):
    """wget -E rules: '/' -> index.html, extensionless text -> .html; host directory first."""
    u = urllib.parse.urlsplit(url)
    path = urllib.parse.unquote(u.path)
    cands = []
    if path in ("", "/"):
        cands.append(f"{u.netloc}/index.html")
    else:
        p = path.lstrip("/")
        cands += [f"{u.netloc}/{p}", f"{u.netloc}/{p}.html", f"{u.netloc}/{p}/index.html"]
    for c in cands:
        if os.path.isfile(os.path.join(d, c)):
            return c
    return None


BAD = ("just a moment", "has been blocked", "attention required", "access denied", "verify you are human")
CHROME = os.path.expanduser("~/.local/chrome-cft/%s/chrome-linux64/chrome" % os.environ.get("MANUK_CHROME_PIN", "145.0.7632.116"))


def chrome_record(url, d):
    """Fallback for pages wget cannot fetch: load in the pinned Chrome (headless, CDP) and save the main
    response body via Network.getResponseBody. A bot-wall / block page is NOT a recording -> returns (None, why)."""
    import asyncio, json, tempfile, time, urllib.request, websockets
    port = 9300 + os.getpid() % 500
    prof = tempfile.mkdtemp(prefix="cpufix-")
    proc = subprocess.Popen([CHROME, "--headless=new", "--no-sandbox", "--disable-gpu", f"--remote-debugging-port={port}",
                             f"--user-data-dir={prof}", "about:blank"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        ws = None
        for _ in range(60):
            try:
                ws = json.load(urllib.request.urlopen(f"http://127.0.0.1:{port}/json"))[0]["webSocketDebuggerUrl"]; break
            except Exception:
                time.sleep(0.5)
        if not ws:
            return None, "chrome did not start"

        async def run():
            async with websockets.connect(ws, max_size=None) as c:
                n = 0
                async def call(m, **p):
                    nonlocal n
                    n += 1; my = n
                    await c.send(json.dumps(dict(id=my, method=m, params=p)))
                    while True:
                        r = json.loads(await c.recv())
                        if r.get("id") == my:
                            return r
                        ev.append(r)
                ev = []
                await call("Network.enable"); await call("Page.enable")
                await call("Page.navigate", url=url)
                end = time.time() + 40
                while time.time() < end:
                    try:
                        ev.append(json.loads(await asyncio.wait_for(c.recv(), 1)))
                    except asyncio.TimeoutError:
                        pass
                    if any(e.get("method") == "Page.loadEventFired" for e in ev):
                        break
                rid = status = None
                for e in ev:
                    if e.get("method") == "Network.responseReceived" and e["params"].get("type") == "Document":
                        rid, status = e["params"]["requestId"], e["params"]["response"]["status"]; break
                if not rid:
                    return None, "no document response"
                b = (await call("Network.getResponseBody", requestId=rid))["result"]
                body = b["body"]
                if b.get("base64Encoded"):
                    import base64; body = base64.b64decode(body).decode("utf-8", "replace")
                return (status, body), None
        got, why = asyncio.run(run())
        if not got:
            return None, why
        status, body = got
        low = body.lower()
        import re
        t = re.search(r"<title[^>]*>(.*?)</title>", low, re.S)
        if any(m in (t.group(1) if t else "") for m in BAD) or (status or 200) >= 400:
            return None, f"bot-wall/block page (http {status})"
        if len(body) < 2000:
            return None, f"tiny body {len(body)}B (http {status})"
        u = urllib.parse.urlsplit(url)
        rel = f"{u.netloc}/index.html"
        os.makedirs(os.path.join(d, u.netloc), exist_ok=True)
        open(os.path.join(d, rel), "w").write(body)
        return rel, None
    except Exception as e:
        return None, f"chrome cdp error {type(e).__name__}"
    finally:
        proc.kill(); shutil.rmtree(prof, ignore_errors=True)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", default=f"{ROOT}/target/cpu-fixtures")
    ap.add_argument("--manifest", default=f"{ROOT}/docs/perf/cpu-fixtures.tsv")
    ap.add_argument("--only", help="record only URLs containing this substring")
    a = ap.parse_args()
    rows = []
    for i, url in enumerate(pages(), 1):
        slug = f"p{i:02d}"
        if a.only and a.only not in url:
            continue
        d = os.path.join(a.root, slug)
        shutil.rmtree(d, ignore_errors=True); os.makedirs(d)
        try:
            r = subprocess.run(["wget", "-q", "-p", "-k", "-E", "-H", "-e", "robots=off", "-U", UA,
                                "--timeout=20", "--tries=2", "-P", d, url],
                               capture_output=True, text=True, timeout=300)
            rc = r.returncode
        except subprocess.TimeoutExpired:
            rc = "timeout"
        main = main_doc(d, url)
        if main:
            rows.append((url, f"{slug}/{main}", "ok"))
        else:
            rel, why = chrome_record(url, d)
            if rel:
                rows.append((url, f"{slug}/{rel}", "ok")); main = rel + " (chrome)"
            else:
                rows.append((url, "", f"unrecorded: wget rc={rc}; chrome: {why}"))
        print(f"{slug} {url} -> {main or 'NONE'} (wget rc={rc})", file=sys.stderr, flush=True)
    if a.only:
        print("--only: manifest not rewritten", file=sys.stderr); return
    with open(a.manifest, "w") as f:
        f.write("# origin_url\tlocal_rel (under target/cpu-fixtures)\tstatus; written by scripts/cpu-fixtures-record.py\n")
        for row in rows:
            f.write("\t".join(row) + "\n")
    print(f"{sum(r[2] == 'ok' for r in rows)}/{len(rows)} pages recorded -> {a.manifest}", file=sys.stderr)


if __name__ == "__main__":
    main()
