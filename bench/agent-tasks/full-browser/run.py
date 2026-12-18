#!/usr/bin/env python3 -I
"""FL.A1 full-browser agent suite runner (model-free: scripted flows, so the number is the BROWSER's, not a model's).
  run.py [--arms manuk,playwright] [--runs 3] [--only A01,B02] [--jobs 2] [--out results.tsv] [--mutate NAME]
Arms: manuk = `manuk-mcp --backend engine --profile DIR --download-dir DIR`; playwright = `@playwright/mcp` on the pinned
Chrome (`--user-data-dir DIR`, headless). Each flow gets a fresh profile; `restart` closes the browser and reopens the SAME profile.
--mutate skip_click  : the click step does nothing        (every flow that needs a click must go red; control)
--mutate no_restart  : `restart` keeps the browser alive  (profile-persistence flows must change verdict; control)
Steps: goto p | click name | type name text [submit] | fill [(name,text)..] | select name val | check name | upload name [files]
       | download name | tab n | close_tab | dialog accept|dismiss [text] | back | wait text | read key | key K | scroll dy | hover name
       | drag from to | restart.  Names match the accessible name, case-insensitive substring, exact match preferred."""
import argparse, concurrent.futures as cf, csv, hashlib, json, os, pathlib, re, shutil, subprocess, sys, tempfile, time
HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path[:0] = [str(HERE), str(ROOT / "python")]
import server, flows, verify                      # noqa: E402
from manuk_client import Manuk                    # noqa: E402
MCP = os.environ.get("MANUK_MCP_BIN", str(ROOT / "target/release/manuk-mcp"))
CHROME = os.environ.get("CHROME_BIN", "/home/patrickd/.local/chrome-cft/bin/google-chrome")
PIN = os.environ.get("MANUK_CHROME_PIN") or (ROOT / "docs/sprint/CHROME_PIN").read_text().strip()
STEP_TIMEOUT = 25
UPDIR = ROOT / "target" / "fb-up"   # inside the repo: Playwright MCP only reads uploads from its allowed roots

def touch():
    try: os.utime(ROOT / ".git/sprint-working")
    except OSError: pass

def pick(cands, name, role=None):
    """cands: [(handle, role, name)] -> handle. exact (case-insens) > prefix > substring; ties -> first."""
    n = name.lower()
    PASSIVE = {"heading", "paragraph", "text", "generic", "img", "main", "navigation", "banner", "contentinfo", "region", "list", "listitem", "StaticText"}
    cands = [c for c in cands if c[1] not in PASSIVE] or cands
    for test in (lambda c: c.lower() == n, lambda c: c.lower().startswith(n), lambda c: n in c.lower()):
        for h, r, c in cands:
            if (role is None or r == role) and test(c): return h
    return None

class Arm:
    def __init__(self, base, profile, dl, mutate=None):
        self.base, self.profile, self.dl, self.mutate = base, profile, dl, mutate
        self.dialog = None; self.m = None; self.start()
    def url(self, p):
        if p.startswith("@ALT@"): return self.base.replace("127.0.0.1", "localhost", 1).split("/f/")[0] + p[5:]
        if p.startswith("http"): return p
        return self.base + p
    def run_step(self, st, T):
        op, a = st[0], st[1:]
        if op == "read": T[a[0]] = self.read(); return
        if op == "goto": return self.goto(self.url(a[0]))
        if op == "restart":
            if self.mutate == "no_restart": return
            self.stop(); self.start(); return
        if op == "click" and self.mutate == "skip_click": return
        if op == "dialog": self.dialog = (a[0], a[1] if len(a) > 1 else ""); return
        if op == "fill":
            for n, t in a[0]: self.type(n, t, False)
            return
        return getattr(self, op)(*a)

class ManukArm(Arm):
    name = "manuk"
    def start(self):
        self.m = Manuk([MCP, "--backend", "engine", "--profile", str(self.profile), "--download-dir", str(self.dl)])
        self.tabn = 1
    def stop(self):
        try: self.m.close()
        except Exception:
            try: self.m.p.kill()
            except Exception: pass
    def nodes(self):
        out = self.m.call("observe")
        c = []
        for ln in out.splitlines():
            mm = re.match(r'\s*\[(h\d+)\]\s+(\S+)\s+"(.*?)"(?:\s|$|\[)', ln)
            if mm: c.append((mm.group(1), mm.group(2), mm.group(3)))
        self.last = out; return c
    def handle(self, name, role=None, wait=3):
        end = time.time() + wait
        while True:
            h = pick(self.nodes(), name, role)
            if h or time.time() > end: break
            time.sleep(0.3)
        if not h: raise RuntimeError(f"no element named {name!r}")
        return h
    def goto(self, u): self.m.call("navigate", url=u)
    def read(self): return self.m.call("extract")
    def click(self, name):
        h = self.handle(name)
        if self.dialog:
            d, self.dialog = self.dialog, None
            self.m.call("dialog", action=d[0] if d[0] == "accept" else "dismiss", **({"text": d[1]} if d[1] else {}))
        self.m.call("act", handle=h, action="click")
    def type(self, name, text, submit=False):
        self.m.call("type", handle=self.handle(name), text=text, **({"submit": True} if submit else {}))
    def select(self, name, v): self.m.call("act", handle=self.handle(name), action="select", value=v)
    def check(self, name): self.m.call("act", handle=self.handle(name), action="check")
    def hover(self, name): self.m.call("act", handle=self.handle(name), action="hover")
    def upload(self, name, files): self.m.call("upload", handle=self.handle(name), paths=[str(UPDIR / f) for f in files], confirm=True)
    def download(self, name): self.m.call("download", handle=self.handle(name))
    def tab(self, n): self.m.call("tabs", action="switch", index=n)
    def close_tab(self): self.m.call("tabs", action="close", index=int(re.findall(r"(\d+)", self.m.call("tabs"))[0]) if False else self._cur())
    def _cur(self):
        t = self.m.call("tabs")
        for ln in t.splitlines():
            if "*" in ln or "current" in ln.lower() or "active" in ln.lower():
                mm = re.search(r"(\d+)", ln)
                if mm: return int(mm.group(1))
        return 2
    def back(self): self.m.call("back")
    def wait(self, text): self.m.call("wait_for", text=text, timeout=8)
    def key(self, k): self.m.call("key", key=k)
    def scroll(self, dy): self.m.call("scroll", dy=dy)
    def drag(self, a, b): self.m.call("drag", **{"from": self.handle(a), "to": self.handle(b)})

class PlaywrightArm(Arm):
    name = "playwright"
    def start(self):
        out = self.profile.parent / "pw-out"; out.mkdir(exist_ok=True)
        self.m = Manuk(["npx", "-y", "@playwright/mcp@0.0.83", "--headless", "--user-data-dir", str(self.profile),
                        "--executable-path", CHROME, "--output-dir", str(out)])
        self.out = out; self.snap = ""
    def stop(self):
        try: self.m.call("browser_close")
        except Exception: pass
        try: self.m.close()
        except Exception:
            try: self.m.p.kill()
            except Exception: pass
    def snapshot(self):
        r = self.m.call("browser_snapshot"); self.snap = r; self.last = r
        c = []
        for ln in r.splitlines():
            mm = re.match(r'\s*-\s+(\w+)\s+"(.*?)"(?:.*?\[ref=([a-z]*\d*e\d+)\])?', ln)
            if mm and mm.group(3): c.append((mm.group(3), mm.group(1), mm.group(2)))
            else:
                m2 = re.match(r'\s*-\s+(\w+)(?:\s+\[.*?\])*\s+\[ref=([a-z]*\d*e\d+)\]:\s*(.+)$', ln)
                if m2: c.append((m2.group(2), m2.group(1), m2.group(3).strip('"')))
        return c
    def ref(self, name, role=None, wait=3):
        end = time.time() + wait
        while True:
            h = pick(self.snapshot(), name, role)
            if h or time.time() > end: break
            time.sleep(0.3)
        if not h: raise RuntimeError(f"no element named {name!r}")
        return h
    def _modal(self, r):
        return r
    def goto(self, u): self.m.call("browser_navigate", url=u)
    def read(self):
        r = self.m.call("browser_evaluate", function="() => document.body ? document.body.innerText : ''")
        txt = r.split("### Result", 1)[-1].split("### Ran", 1)[0]
        if not txt.strip() or "\\n" not in txt and len(txt) < 3: txt = self.m.call("browser_snapshot")
        # PDFs / non-DOM pages: fall back to the page snapshot
        return txt + "\n" + self.m.call("browser_snapshot")
    def click(self, name):
        ref = self.ref(name)
        r = self.m.call("browser_click", element=name, target=ref)
        self.after(r)
    def after(self, r):
        if "dialog" in r.lower() and "modal state" in r.lower():
            d, self.dialog = self.dialog or ("accept", ""), None
            self.m.call("browser_handle_dialog", accept=(d[0] == "accept"), **({"promptText": d[1]} if d[1] else {}))
        return r
    def type(self, name, text, submit=False):
        self.m.call("browser_type", element=name, target=self.ref(name), text=text, **({"submit": True} if submit else {}))
    def select(self, name, v): self.m.call("browser_select_option", element=name, target=self.ref(name), values=[v])
    def check(self, name): self.m.call("browser_click", element=name, target=self.ref(name))
    def hover(self, name): self.m.call("browser_hover", element=name, target=self.ref(name))
    def upload(self, name, files):
        r = self.m.call("browser_click", element=name, target=self.ref(name))
        self.m.call("browser_file_upload", paths=[str(UPDIR / f) for f in files])
    def download(self, name):
        r = self.m.call("browser_click", element=name, target=self.ref(name))
        time.sleep(1.5)
        for f in list(self.out.glob("*")):
            if f.is_file() and not f.name.startswith(("page-", "console-", "network-")):
                shutil.copy(f, self.dl / f.name)
    def tab(self, n): self.m.call("browser_tabs", action="select", index=n - 1)
    def close_tab(self): self.m.call("browser_tabs", action="close")
    def back(self): self.m.call("browser_navigate_back")
    def wait(self, text): self.m.call("browser_wait_for", text=text, time=0) if False else self.m.call("browser_wait_for", text=text)
    def key(self, k): self.m.call("browser_press_key", key=k)
    def scroll(self, dy): self.m.call("browser_evaluate", function=f"() => window.scrollBy(0,{dy})")
    def drag(self, a, b): self.m.call("browser_drag", startElement=a, startTarget=self.ref(a), endElement=b, endTarget=self.ref(b))

if os.environ.get("FB_TRACE"):
    _c = Manuk.call
    def _traced(self, name, **kw):
        r = _c(self, name, **kw); print(f"   >> {name} {json.dumps(kw)[:100]} -> {r[:400]!r}", flush=True); return r
    Manuk.call = _traced
ARMS = {"manuk": ManukArm, "playwright": PlaywrightArm}

def run_flow(port, arm_name, fl, mutate=None):
    touch(); fid = fl["id"]; server.reset(fid)
    tmp = pathlib.Path(tempfile.mkdtemp(prefix=f"fb-{arm_name}-{fid}-")); UPDIR.mkdir(parents=True, exist_ok=True)
    for n, b in verify.FILES.items(): (UPDIR / n).write_bytes(b)
    prof, dl = tmp / "profile", tmp / "dl"; prof.mkdir(); dl.mkdir()
    t0 = time.time(); T = {}; err = ""; arm = None
    try:
        arm = ARMS[arm_name](f"http://127.0.0.1:{port}/f/{fid}/", prof, dl, mutate)
        for st in fl["steps"]:
            try: arm.run_step(st, T)
            except Exception as e:
                err = f"step {st[0]}: {str(e)[:160]}"; break
    except Exception as e:
        err = f"start: {str(e)[:160]}"
    finally:
        time.sleep(0.5)      # let a debounced / in-flight page beacon land before the browser closes (both arms alike)
        if arm:
            try: arm.stop()
            except Exception: pass
    time.sleep(0.3)
    X = {"dl": {f.name: hashlib.sha256(f.read_bytes()).hexdigest() for f in dl.glob("*") if f.is_file()}}
    ok, why = verify.check(fl["verify"], fid, server.events(fid), T, X)
    shutil.rmtree(tmp, ignore_errors=True)
    ok = ok and not err      # frozen rule: every step must complete AND the server-side condition must hold
    return {"arm": arm_name, "flow": fid, "family": fl["family"], "pass": int(ok), "seconds": round(time.time() - t0, 1),
            "why": (err + " | " if err else "") + why[:300], "chrome_ver": PIN}

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--arms", default="manuk,playwright"); ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--only", default=""); ap.add_argument("--jobs", type=int, default=2)
    ap.add_argument("--out", default=str(HERE / "results.tsv")); ap.add_argument("--mutate", default=None)
    a = ap.parse_args()
    port, _ = server.start()
    sel = [f for f in flows.FLOWS if not a.only or f["id"] in a.only.split(",")]
    rows = []
    cols = ["arm", "run", "flow", "family", "pass", "seconds", "chrome_ver", "why"]
    out = open(a.out, "w", newline=""); w = csv.DictWriter(out, cols, delimiter="\t", extrasaction="ignore"); w.writeheader()
    for run in range(1, a.runs + 1):
        for arm in a.arms.split(","):
            # flows share one server log keyed by flow id, so the same flow never runs twice at once
            with cf.ThreadPoolExecutor(a.jobs) as ex:
                futs = [ex.submit(run_flow, port, arm, f, a.mutate) for f in sel]
                for fu in futs:
                    r = fu.result(); r["run"] = run; rows.append(r); w.writerow(r); out.flush()
                    print(f"{arm} r{run} {r['flow']} {'PASS' if r['pass'] else 'FAIL'} {r['seconds']}s  {'' if r['pass'] else r['why'][:150]}", flush=True)
    for arm in a.arms.split(","):
        per = [sum(r["pass"] for r in rows if r["arm"] == arm and r["run"] == k) for k in range(1, a.runs + 1)]
        print(f"SUMMARY {arm}: passes per run {per} of {len(sel)}")
if __name__ == "__main__": main()
