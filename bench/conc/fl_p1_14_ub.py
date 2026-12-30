#!/usr/bin/env python3 -I
"""FL.P1.14 upper bound: what could lazy inline-handler compile save at most on /heavy (N=5, engine full profile, peak PSS/5)?
Arm ub-on = the 1500 onclick= buttons; arm ub-data = the same page with data-onclick= (no handler is ever compiled or wired).
usage: fl_p1_14_ub.py [R=3]   MANUK_MCP_BIN=<release manuk-mcp>"""
import sys, threading, time, types, statistics
import os
sys.path.append(os.path.dirname(os.path.abspath(__file__)))  # append: bench/conc/bisect.py shadows the stdlib
import harness, fixtures
cv=harness.pin()
def page(attr):
    rows="".join(f'<tr><td>Row {i}</td><td><button {attr}="pick({i})">Pick {i}</button></td></tr>' for i in range(1500))
    return fixtures._page("Heavy",f'<h2 id=o>none</h2><table>{rows}</table>',"function pick(i){document.getElementById('o').textContent='PICKED-'+i}")
fixtures.PAGES["/ub-on"]=page("onclick")
# the data- arm keeps the click working with ONE delegated listener, so both arms run the full heavy trace
fixtures.PAGES["/ub-data"]=page("data-onclick").replace("</script>","document.addEventListener('click',function(e){var a=e.target.getAttribute&&e.target.getAttribute('data-onclick');if(a)pick(+a.slice(5,-1))})</script>")
srv=fixtures.serve(); threading.Thread(target=srv.serve_forever,daemon=True).start()
base=f"http://127.0.0.1:{srv.server_address[1]}"
CMD=[harness.mcp_bin(),"--backend","engine","--agent-profile=full"]
def cell(path):
    cl=[]
    try:
        for i in range(5):
            c=harness.Stdio(CMD,{}); c.hello(); cl.append(c)
        peak=[0]*5; stop=threading.Event(); bad=[]
        def watch():
            while not stop.is_set():
                for i,c in enumerate(cl): peak[i]=max(peak[i],harness.pss_kb(c.p.pid))
                time.sleep(0.001)
        def run(i):
            a=harness.Agent(types.SimpleNamespace(surface="manuk",shared_proc=None),i,base,None,[]); a.cli=cl[i]
            if not a.run_trace([("nav",path,"Heavy"),("click",("button","Pick 1337"),"PICKED-1337")]): bad.append(i)
        w=threading.Thread(target=watch); w.start()
        ts=[threading.Thread(target=run,args=(i,)) for i in range(5)]
        for t in ts: t.start()
        for t in ts: t.join()
        time.sleep(0.2); stop.set(); w.join()
        if bad: sys.exit("fail")
        return sum(peak)/5/1024
    finally:
        for c in cl: c.close()
res={}
R=int(sys.argv[1]) if len(sys.argv)>1 else 3
for r in range(R):
    for p in (("/ub-on","/ub-data") if r%2==0 else ("/ub-data","/ub-on")):
        v=cell(p); res.setdefault(p,[]).append(v); print(cv,r+1,p[1:],f"{v:.2f}",sep="\t",flush=True)
for k,v in res.items(): print(cv,"summary",k[1:],f"{statistics.mean(v):.2f} [{min(v):.2f}-{max(v):.2f}]",sep="\t")
gap=statistics.mean(res["/ub-on"])-statistics.mean(res["/ub-data"])
print(cv,"upper_bound_mb",f"{gap:.2f}",f"reaches_1MB={gap>=1.0}",sep="\t")
