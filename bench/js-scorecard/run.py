#!/usr/bin/env python3 -I
"""W7.T1 JS-SCORECARD harness. Same kernel.js under SpiderMonkey (manuk-mcp page) and V8 (node). 3 runs each.
usage: run.py [--runs 3] -> TSV rows on stdout. Rows: process_cold_ms, rss_mb, kernel timings, per-realm ms/MB."""
import sys, os, re, json, time, subprocess, argparse, threading, http.server, functools
HERE=os.path.dirname(os.path.abspath(__file__)); ROOT=os.path.join(HERE,"..","..")
sys.path.insert(0,os.path.join(ROOT,"python")); from manuk_client import Manuk
ap=argparse.ArgumentParser(); ap.add_argument("--runs",type=int,default=3); a=ap.parse_args()
pin=os.environ.get("MANUK_CHROME_PIN","")
h=functools.partial(http.server.SimpleHTTPRequestHandler,directory=HERE)
class Q(http.server.SimpleHTTPRequestHandler):
    def log_message(s,*x): pass
srv=http.server.ThreadingHTTPServer(("127.0.0.1",0),functools.partial(Q,directory=HERE)); port=srv.server_address[1]
threading.Thread(target=srv.serve_forever,daemon=True).start()
def rss_mb(pid):
    try: return int(re.search(r"VmHWM:\s+(\d+)",open(f"/proc/{pid}/status").read()).group(1))/1024
    except Exception: return None
def sm(page):
    t0=time.time()
    with Manuk([os.path.join(ROOT,"target/release/manuk-mcp")]) as m:
        m.call("navigate",url=f"http://127.0.0.1:{port}/{page}")
        o=m.call("observe"); wall=(time.time()-t0)*1000
        rss=rss_mb(m.p.pid)
    d={m_[0]:float(m_[1]) for m_ in re.findall(r"M (\w+) ([\d.]+)",o)}
    return (d or None), wall, rss
def v8(mode):
    t0=time.time(); p=subprocess.Popen(["/usr/bin/time","-f","%M","node",os.path.join(HERE,"v8.js"),mode],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
    out,err=p.communicate(); wall=(time.time()-t0)*1000
    x=re.search(r"RESULT (\{.*\})",out); return (json.loads(x.group(1)) if x else None), wall, int(err.split()[-1])/1024
def nullproc():
    t0=time.time(); p=subprocess.Popen(["/usr/bin/time","-f","%M","node","-e","0"],stderr=subprocess.PIPE,text=True); _,err=p.communicate()
    return (time.time()-t0)*1000, int(err.split()[-1])/1024
print("engine\tmetric\trun\tvalue\tunit\tchrome_ver")
def row(e,m,r,v,u): print(f"{e}\t{m}\t{r}\t{v:.2f}\t{u}\t{pin}",flush=True)
for r in range(1,a.runs+1):
    k,w,rs=sm("page.html"); assert k, "SM kernel produced no RESULT"
    row("spidermonkey","kernel_session_wall",r,w,"ms"); row("spidermonkey","kernel_session_rss",r,rs,"MB")
    for kk,v in k.items(): row("spidermonkey","kernel_"+kk,r,v,"ms")
    k,w,rs=sm("empty.html"); row("spidermonkey","empty_page_session_wall",r,w,"ms"); row("spidermonkey","empty_page_session_rss",r,rs,"MB")
    k,w,rs=v8("kernel"); assert k
    row("v8","kernel_process_wall",r,w,"ms"); row("v8","kernel_process_rss",r,rs,"MB")
    for kk,v in k.items(): row("v8","kernel_"+kk,r,v,"ms")
    k,w,rs=sm("realms.html"); assert k
    row("spidermonkey","50_iframe_realms",r,k["iframe_realms_ms"],"ms"); row("spidermonkey","50_iframe_realms_rss",r,rs,"MB")
    k,w,rs=v8("realms"); assert k
    row("v8","50_vm_contexts",r,k["iframe_realms_ms"],"ms"); row("v8","50_vm_contexts_rss",r,rs,"MB")
    w,rs=nullproc(); row("v8","empty_process_wall",r,w,"ms"); row("v8","empty_process_rss",r,rs,"MB")
