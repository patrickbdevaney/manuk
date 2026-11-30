#!/usr/bin/env python3
"""W7.R2: price the RESIDUAL legacy -webkit-box layout (the row/flex half that is NOT implemented) on the W7.I1 corpus.
usage: render-webkit-box-price.py CORPUS CSS_DIR RUN1.tsv [RUN2.tsv ...]   (fetches html + <=12 sheets per site into CSS_DIR once)
A site is 'row-box' if some rule declares display:-webkit-(inline-)box AND (-webkit-box-orient:(horizontal|inline-axis) OR
-webkit-box-flex/-pack/-align/-ordinal-group) and NOT -webkit-box-orient:vertical in the same rule block. 'clamp-only' = -webkit-box
with -webkit-line-clamp or orient:vertical (implemented). Reports sites per class and mean shape of each class from the runs."""
import hashlib, os, re, sys, urllib.parse, urllib.request
from concurrent.futures import ThreadPoolExecutor
corpus, cssdir, runs = sys.argv[1], sys.argv[2], sys.argv[3:]
os.makedirs(cssdir, exist_ok=True)
def key(u): return hashlib.md5(u.encode()).hexdigest()[:10]
def get(u):
    try:
        r = urllib.request.Request(u, headers={"User-Agent": "Mozilla/5.0 (X11; Linux x86_64) Chrome/145.0.0.0 Safari/537.36"})
        return urllib.request.urlopen(r, timeout=15).read(600000).decode("utf-8", "replace")
    except Exception: return ""
def one(u):
    p = os.path.join(cssdir, key(u) + ".css")
    if os.path.exists(p): return
    h = get(u); css = "\n".join(re.findall(r"<style[^>]*>(.*?)</style>", h, re.S | re.I))
    for tag in re.findall(r"<link\b[^>]*>", h, re.I)[:60]:
        if re.search(r"rel=[\"']?stylesheet", tag, re.I):
            m = re.search(r"href=[\"']([^\"']+)", tag, re.I)
            if m: css += "\n" + get(urllib.parse.urljoin(u, m.group(1).replace("&amp;", "&")))
    open(p, "w", encoding="utf-8").write(css)
urls = [l.split()[1] for l in open(corpus) if l.strip() and not l.startswith("#") and len(l.split()) >= 2]
with ThreadPoolExecutor(8) as ex: list(ex.map(one, urls))
def classify(css):
    row = clamp = False
    for blk in re.findall(r"\{([^{}]*)\}", css):
        if not re.search(r"display\s*:\s*-webkit-(inline-)?box", blk): continue
        if re.search(r"-webkit-box-orient\s*:\s*vertical|-webkit-line-clamp", blk): clamp = True
        elif re.search(r"-webkit-box-(orient\s*:\s*(horizontal|inline-axis)|flex|pack|align|ordinal-group)", blk): row = True
        else: clamp = clamp  # bare box: block-level, implemented
    return row, clamp
cls = {}
for u in urls:
    p = os.path.join(cssdir, key(u) + ".css")
    cls[u] = classify(open(p, encoding="utf-8", errors="replace").read()) if os.path.exists(p) else None
print("sites classified:", sum(v is not None for v in cls.values()), "row-box:", sum(1 for v in cls.values() if v and v[0]),
      "clamp/vertical:", sum(1 for v in cls.values() if v and v[1]))
for r in runs:
    rows = [l.rstrip("\n").split("\t") for l in open(r)]; hdr = rows[0]
    ui = hdr.index("url") if "url" in hdr else 0
    si = next(i for i, h in enumerate(hdr) if "shape" in h.lower())
    sh = {}
    for x in rows[1:]:
        try: sh[x[ui]] = float(x[si])
        except Exception: pass
    def stat(f):
        v = [sh[u] for u in urls if u in sh and cls[u] and f(cls[u])]
        return (len(v), round(sum(v) / len(v), 4) if v else None, sum(1 for s in v if s < (75 if s > 1.5 else .75)))
    allv = [sh[u] for u in urls if u in sh]
    print(os.path.basename(r), "all:", len(allv), round(sum(allv)/len(allv), 4), "| row-box (n, mean, n<0.75):", stat(lambda c: c[0]),
          "| clamp (n, mean, n<0.75):", stat(lambda c: c[1]), "| neither:", stat(lambda c: not c[0] and not c[1]))
