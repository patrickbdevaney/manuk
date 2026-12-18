#!/usr/bin/env python3 -I
"""FL.J2 harness: SpiderMonkey tier cost (MANUK_JIT_MODE=full|baseline|none) through target/release/a11y-dump.
 kernels : bench/own-js/page.html (4 cold kernels, in-page ms)      realm : MB/realm = (50-iframe page RSS - empty page RSS)/50
 call    : wall of a11y-dump on an empty local page (agent one-shot, ms)      settle: wall of a11y-dump on the first N corpus sites (live web)
usage: run.py --runs 3 [--sites 20] [--only kernels,realm,call,settle] [--out FILE]   Rows: tier metric key run value unit chrome_ver"""
import sys, os, re, subprocess, argparse, threading, http.server, functools, time, resource
ROOT=os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)),"..",".."))
ap=argparse.ArgumentParser(); ap.add_argument("--runs",type=int,default=3); ap.add_argument("--sites",type=int,default=20)
ap.add_argument("--only",default="kernels,realm,call,settle"); ap.add_argument("--out"); ap.add_argument("--timeout",type=float,default=30)
ap.add_argument("--bin",default=os.path.join(ROOT,"target/release/a11y-dump")); a=ap.parse_args()
pin=os.environ.get("MANUK_CHROME_PIN") or sys.exit("MANUK_CHROME_PIN must be set")
MODES=["full","baseline","none"]; only=a.only.split(",")
class Q(http.server.SimpleHTTPRequestHandler):
    def log_message(s,*x): pass
def serve(d):
    s=http.server.ThreadingHTTPServer(("127.0.0.1",0),functools.partial(Q,directory=d)); threading.Thread(target=s.serve_forever,daemon=True).start(); return s.server_address[1]
p1=serve(os.path.join(ROOT,"bench/own-js")); p2=serve(os.path.join(ROOT,"bench/js-scorecard"))
rows=[]
def run(url,mode):
    """-> (wall_ms, maxrss_mb, stdout) ; rss of the child only (RUSAGE_CHILDREN delta is unreliable, so use /usr/bin/time -f)."""
    env=dict(os.environ,MANUK_JIT_MODE=mode); t=time.time()
    r=subprocess.run(["/usr/bin/time","-f","RSSKB %M",a.bin,url],capture_output=True,text=True,env=env,timeout=a.timeout*4)
    ms=(time.time()-t)*1000; m=re.search(r"RSSKB (\d+)",r.stderr)
    return ms,(int(m.group(1))/1024 if m else float("nan")),r.stdout
def add(*x): rows.append(x+(pin,)); print("\t".join(str(v) for v in x+(pin,)),flush=True)
for r in range(1,a.runs+1):
  for mode in MODES:
    if "kernels" in only:
        _,_,o=run(f"http://127.0.0.1:{p1}/page.html",mode); d=re.findall(r"M (\w+) ([\d.]+) C (-?[\d.e+]+)",o); assert len(d)==4,(mode,o[:200])
        for n,ms,c in d: add(mode,"kernel_ms",n,r,ms,"ms")
    if "call" in only:
        ms,rss,_=run(f"http://127.0.0.1:{p2}/empty.html",mode); add(mode,"call_ms","empty",r,round(ms,1),"ms"); add(mode,"call_rss","empty",r,round(rss,1),"MB")
    if "realm" in only:
        _,e,_=run(f"http://127.0.0.1:{p2}/empty.html",mode); _,f,_=run(f"http://127.0.0.1:{p2}/realms.html",mode)
        add(mode,"mb_per_realm","50iframes",r,round((f-e)/50,3),"MB")
    if "settle" in only:
        urls=[l.split()[-1] for l in open(os.path.join(ROOT,"docs/bench/corpus-crux-trend.txt")) if l.strip() and not l.startswith("#")][:a.sites]
        for u in urls:
            try: ms,_,_=run(u,mode); add(mode,"settle_ms",u,r,round(ms,1),"ms")
            except subprocess.TimeoutExpired: add(mode,"settle_ms",u,r,"TIMEOUT","ms")
if a.out: open(a.out,"w").write("tier\tmetric\tkey\trun\tvalue\tunit\tchrome_ver\n"+"\n".join("\t".join(str(v) for v in x) for x in rows)+"\n")
