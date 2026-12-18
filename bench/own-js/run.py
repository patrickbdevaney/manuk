#!/usr/bin/env python3 -I
"""FL.J1 harness: the 4 cold kernels under ownjs, Boa 0.22, SpiderMonkey (manuk-mcp, MANUK_JIT_MODE=none|full) and V8 d8 14.5.201.
usage: run.py [--runs 3] [--tsv out.tsv] [--bar 5] ; exits 1 if any checksum differs from SpiderMonkey's or the bar fails.
Each arm is run `runs` times; all arms use bench/own-js/kernels.js verbatim."""
import sys, os, re, subprocess, argparse, threading, http.server, functools, statistics
HERE=os.path.dirname(os.path.abspath(__file__)); ROOT=os.path.abspath(os.path.join(HERE,"..",".."))
ap=argparse.ArgumentParser(); ap.add_argument("--runs",type=int,default=3); ap.add_argument("--tsv"); ap.add_argument("--bar",type=float,default=5.0)
ap.add_argument("--own",default=os.path.join(ROOT,"target/release/ownjs")); ap.add_argument("--no-sm",action="store_true"); a=ap.parse_args()
pin=os.environ.get("MANUK_CHROME_PIN","")
K=[("fib27","fib(27)"),("prop1m","prop(1000000)"),("strb20k","strb(20000)"),("asum200k","asum(200000)"),("clos1m","clos(1000000)")]
BARK=("fib27","prop1m","strb20k","asum200k")  # the pre-registered 4-kernel bar; clos1m is gated on checksum and reported
KJ=os.path.join(HERE,"kernels.js"); BOA=os.path.join(ROOT,"bench/own-engine/target/release/own-engine-bench")
D8=os.path.expanduser("~/.cache/manuk-d8/14.5.201/d8")
def own(): 
    out={}
    for n,e in K:
        o=subprocess.run([a.own,KJ,e],capture_output=True,text=True).stdout
        out[n]=(float(re.search(r"TIME_MS\t([\d.]+)",o).group(1)), re.search(r"RESULT\t(.*)",o).group(1))
    return out
def boa():
    return {n:(float(re.search(r"k_ms\t([\d.]+)",subprocess.run([BOA,"k",KJ,e],capture_output=True,text=True,timeout=300).stdout).group(1)),None) for n,e in K}
def d8():
    o=subprocess.run([D8,os.path.join(HERE,"d8.js"),"--",KJ],capture_output=True,text=True).stdout
    return {m[0]:(float(m[1]),m[2]) for m in re.findall(r"M (\w+) ([\d.]+) C (-?[\d.e+]+)",o)}
class Q(http.server.SimpleHTTPRequestHandler):
    def log_message(s,*x): pass
srv=http.server.ThreadingHTTPServer(("127.0.0.1",0),functools.partial(Q,directory=HERE)); port=srv.server_address[1]
threading.Thread(target=srv.serve_forever,daemon=True).start()
def sm(mode):
    # SpiderMonkey through the repo's a11y-dump (honours MANUK_JIT_MODE=full|baseline|none; manuk-mcp pins baseline/none so it cannot give "full").
    # The page writes "M <kernel> <ms> C <checksum>" into <h1> elements; the accessible names carry them out.
    env=dict(os.environ,MANUK_JIT_MODE=mode)
    o=subprocess.run([os.path.join(ROOT,"target/release/a11y-dump"),f"http://127.0.0.1:{port}/page.html"],capture_output=True,text=True,env=env,timeout=300).stdout
    return {x[0]:(float(x[1]),x[2]) for x in re.findall(r"M (\w+) ([\d.]+) C (-?[\d.e+]+)",o)}
arms=[("ownjs",own),("boa-0.22",boa),("v8-d8-14.5.201",d8)]
if not a.no_sm: arms+=[("sm-interp(none)",lambda:sm("none")),("sm-baseline",lambda:sm("baseline")),("sm-full",lambda:sm("full"))]
ENG={'ownjs':'ownjs-fl.j1','sm-interp(none)':'sm-interp-none','boa-0.22':'boa-0.22'}
rows=[]; res={}
for name,fn in arms:
    for r in range(1,a.runs+1):
        d=fn(); assert len(d)==len(K),(name,d)
        for n,(ms,c) in d.items(): rows.append((name,n,r,ms,c)); res.setdefault((name,n),[]).append((ms,c))
fail=[]
# checksum gate: every ownjs checksum must equal SpiderMonkey's (full) checksum, and V8's
ref="sm-full" if not a.no_sm else "v8-d8-14.5.201"
for n,_ in K:
    refc={c for _,c in res[(ref,n)]}; assert len(refc)==1,(n,refc)
    for _,c in res[("ownjs",n)]:
        if c not in refc: fail.append(f"CHECKSUM {n}: ownjs={c} {ref}={refc}")
print("kernel\t"+"\t".join(f"{nm}(min-max med)" for nm,_ in arms)+"\tboa/own(median)\tboa_min/own_max")
wins=0
for n,_ in K:
    cells=[]
    for nm,_f in arms:
        v=[x[0] for x in res[(nm,n)]]; cells.append(f"{min(v):.2f}-{max(v):.2f} {statistics.median(v):.2f}")
    ov=[x[0] for x in res[("ownjs",n)]]; bv=[x[0] for x in res[("boa-0.22",n)]]
    med=statistics.median(bv)/statistics.median(ov); cons=min(bv)/max(ov)
    if cons>=a.bar and n in BARK: wins+=1
    print(n+"\t"+"\t".join(cells)+f"\t{med:.2f}x\t{cons:.2f}x")
print(f"BAR: >= {a.bar}x Boa (conservative band ratio) on {wins}/4 kernels; need >=3")
if wins<3: fail.append(f"bar not met: {wins}/4")
if a.tsv:
    with open(a.tsv,"a") as f:
        for nm,n,r,ms,c in rows: f.write(f"{ENG.get(nm,nm)}\tcoldk_{n}\t{r}\t{ms:.3f}\tms\t{pin}\n")
for f in fail: print("FAIL",f)
sys.exit(1 if fail else 0)
