#!/usr/bin/env python3
"""FL.H1.3: image-like boxes painted in the first 1280x720 viewport, Chrome vs manuk, same JS through
manuk-mcp `evaluate` (--backend chrome|engine). usage: fl-h13-census.py MANUK_MCP OUT.tsv [ids...]"""
import json, os, subprocess, sys, time
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, "python"))
from manuk_client import Manuk

JS = r"""(function(){
var K={img:[0,0],img_unloaded:[0,0],svg:[0,0],canvas:[0,0],video:[0,0],iframe:[0,0],bg:[0,0]};
function add(k,a){K[k][0]++;K[k][1]+=a;}
var all=document.getElementsByTagName('*');
for(var i=0;i<all.length&&i<20000;i++){
 var e=all[i],t=(e.localName||'').toLowerCase(),r=e.getBoundingClientRect();
 var w=Math.min(r.right,1280)-Math.max(r.left,0),h=Math.min(r.bottom,720)-Math.max(r.top,0);
 if(!(w>2&&h>2))continue;
 var s=getComputedStyle(e);
 if(s.visibility==='hidden'||s.display==='none'||s.opacity==='0')continue;
 var a=Math.round(w*h);
 if(t==='img')add(e.complete&&e.naturalWidth>0?'img':'img_unloaded',a);
 else if(t==='svg'||t==='canvas'||t==='video'||t==='iframe')add(t,a);
 if(s.backgroundImage&&s.backgroundImage.indexOf('url(')>=0)add('bg',a);
}
return JSON.stringify({n:all.length,k:K,title:document.title.slice(0,60)});
})()"""
ENGINE_JS = "console.warn('CENSUS ' + " + JS + ")"

def engine(manuk, url):
    try:
        p = subprocess.run([manuk, "render", url, "-o", "/tmp/h13-census.png", "--width", "1280", "--height", "720", "--gui-path"],
                           capture_output=True, text=True, timeout=90, env=dict(os.environ, MANUK_RENDER_EVAL=ENGINE_JS))
    except subprocess.TimeoutExpired:
        return {"err": "timeout"}
    for line in (p.stdout + p.stderr).splitlines():
        if "CENSUS {" in line:
            return json.JSONDecoder().raw_decode(line[line.index("CENSUS {") + 7:])[0]
    return {"err": f"no census line rc={p.returncode}"}

def one(binp, backend, url):
    try:
        with Manuk([binp, "--backend", backend, "--allow-eval"]) as m:
            m.call("navigate", url=url)
            time.sleep(4)
            out = m.call("evaluate", expression=JS)
            line = [l for l in out.splitlines() if '"k"' in l]
            if not line: return {"err": out.replace("\n", " ")[:300]}
            v = json.loads(line[0])
            if isinstance(v, str): v = json.loads(v)
            return v
    except Exception as e:
        return {"err": repr(e)[:300]}

def main():
    binp, outp, ids = sys.argv[1], sys.argv[2], sys.argv[3:]
    urls = {l.split("\t")[0]: l.rstrip("\n").split("\t")[2] for l in open(os.path.join(ROOT, "docs/sprint/w7/human-corpus.tsv"))}
    pin = os.environ["MANUK_CHROME_PIN"]
    with open(outp, "a") as f:
        for sid in ids:
            for backend in ("chrome", "engine"):
                v = one(binp, backend, urls[sid]) if backend == "chrome" else engine(os.environ.get("MANUK", os.path.join(os.path.dirname(binp), "manuk")), urls[sid])
                row = f"{sid}\t{backend}\t{json.dumps(v)}\tchrome_ver={pin}"
                print(row, flush=True); f.write(row + "\n"); f.flush()
                open(os.path.join(ROOT, "..", "manuk", ".git", "sprint-working"), "a").close()

main()
