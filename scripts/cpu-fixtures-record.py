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
UA = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/145.0.0.0 Safari/537.36"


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
    """Fallback for pages wget cannot fetch: load in the pinned Chrome (CDP) and save the main-frame response body
    via Network.getResponseBody. Chrome runs headful on a private Xvfb display when Xvfb exists (headless Chrome's
    'HeadlessChrome' UA and fingerprint get WAF 500 / Cloudflare challenges that a real window does not), with the
    same UA string as wget. Every main-frame document is checked at its load event: an interstitial (Cloudflare
    'Just a moment' etc.) that later navigates to the real page is waited out; the LAST document is the recording.
    A bot-wall / block page that never clears is NOT a recording -> returns (None, why)."""
    import asyncio, base64, json, re, tempfile, time, urllib.request, websockets
    import socket
    with socket.socket() as so:  # a fresh port per page: one run records several pages from one pid
        so.bind(("127.0.0.1", 0)); port = so.getsockname()[1]
    prof = tempfile.mkdtemp(prefix="cpufix-")
    env = dict(os.environ); xvfb = None
    if shutil.which("Xvfb") and not os.environ.get("CPUFIX_HEADLESS"):
        disp = next(f":{k}" for k in range(200, 500) if not os.path.exists(f"/tmp/.X11-unix/X{k}"))
        xvfb = subprocess.Popen(["Xvfb", disp, "-screen", "0", "1366x900x24", "-nolisten", "tcp"],
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        env["DISPLAY"] = disp; time.sleep(1)
        mode = []
    else:
        mode = ["--headless=new"]
    proc = subprocess.Popen([CHROME, *mode, "--no-sandbox", "--disable-gpu", "--no-first-run", "--no-default-browser-check",
                             "--disable-blink-features=AutomationControlled", f"--user-agent={UA}", "--window-size=1366,900",
                             f"--remote-debugging-port={port}", f"--user-data-dir={prof}", "about:blank"],
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=env)

    def verdict(status, body):
        t = re.search(r"<title[^>]*>(.*?)</title>", body.lower(), re.S)
        if any(m in (t.group(1) if t else "") for m in BAD) or status in (401, 403, 407, 429) or (status or 200) >= 500:
            return f"bot-wall/block page (http {status})"
        if len(body) < 2000:
            return f"tiny body {len(body)}B (http {status})"
        return None  # a 404/410 with a real app shell is what the browser renders: it is the page

    try:
        ws = None
        for _ in range(60):
            try:
                ws = [t for t in json.load(urllib.request.urlopen(f"http://127.0.0.1:{port}/json")) if t.get("type") == "page"][0]["webSocketDebuggerUrl"]; break
            except Exception:
                time.sleep(0.5)
        if not ws:
            return None, "chrome did not start"

        async def run():
            async with websockets.connect(ws, max_size=None) as c:
                n = 0; q = []
                async def call(m, **p):
                    nonlocal n
                    n += 1; my = n
                    await c.send(json.dumps(dict(id=my, method=m, params=p)))
                    while True:
                        r = json.loads(await c.recv())
                        if r.get("id") == my:
                            return r
                        q.append(r)
                await call("Network.enable"); await call("Page.enable")
                top = (await call("Page.getFrameTree"))["result"]["frameTree"]["frame"]["id"]
                await call("Page.navigate", url=url)
                last, why = None, "no document response"
                end = time.time() + 45
                while time.time() < end:
                    if q:
                        e = q.pop(0)
                    else:
                        try:
                            e = json.loads(await asyncio.wait_for(c.recv(), 1))
                        except asyncio.TimeoutError:
                            continue
                    m, p = e.get("method"), e.get("params", {})
                    if m == "Network.responseReceived" and p.get("type") == "Document" and p.get("frameId") == top:
                        last = (p["requestId"], p["response"]["status"])
                    elif m == "Page.loadEventFired" and last:
                        b = (await call("Network.getResponseBody", requestId=last[0])).get("result")
                        if not b:
                            continue
                        body = base64.b64decode(b["body"]).decode("utf-8", "replace") if b.get("base64Encoded") else b["body"]
                        why = verdict(last[1], body)
                        if not why:
                            return body, None
                        # an interstitial may still navigate to the real page: keep listening until the deadline
                return None, why
        body, why = asyncio.run(run())
        if body is None:
            return None, why
        u = urllib.parse.urlsplit(url)
        rel = f"{u.netloc}/index.html"
        os.makedirs(os.path.join(d, u.netloc), exist_ok=True)
        open(os.path.join(d, rel), "w").write(body)
        return rel, None
    except Exception as e:
        return None, f"chrome cdp error {type(e).__name__}"
    finally:
        proc.kill(); proc.wait()
        if xvfb:
            xvfb.kill(); xvfb.wait()
        shutil.rmtree(prof, ignore_errors=True)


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
