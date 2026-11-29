#!/usr/bin/env python3
"""W7.I1: build the per-site CSS cache (<md5(url)[:10]>.css = inline <style> + linked stylesheets, <=12 sheets, <=600KB each)
from a tri-sweep run's iso dirs (engine-fetch.html). usage: render-headroom-css.py ISO_PARENT_DIR OUT_DIR"""
import glob, hashlib, os, re, sys, urllib.parse, urllib.request
from concurrent.futures import ThreadPoolExecutor
iso, out = sys.argv[1], sys.argv[2]; os.makedirs(out, exist_ok=True)
def get(u):
    try:
        r = urllib.request.Request(u, headers={"User-Agent": "Mozilla/5.0 (X11; Linux x86_64) Chrome/145.0.0.0 Safari/537.36"})
        return urllib.request.urlopen(r, timeout=15).read(600000).decode("utf-8", "replace")
    except Exception: return ""
def one(url_key):
    url, key = url_key
    f = glob.glob(os.path.join(iso, key, "*.engine-fetch.html"))
    if not f: return
    h = open(f[0], encoding="utf-8", errors="replace").read()
    css = "\n".join(re.findall(r"<style[^>]*>(.*?)</style>", h, re.S | re.I))
    hrefs = []
    for tag in re.findall(r"<link\b[^>]*>", h, re.I):
        if re.search(r"rel=[\"']?stylesheet", tag, re.I):
            m = re.search(r"href=[\"']([^\"']+)", tag, re.I)
            if m: hrefs.append(urllib.parse.urljoin(url, m.group(1).replace("&amp;", "&")))
    for u in hrefs[:12]: css += "\n" + get(u)
    open(os.path.join(out, key + ".css"), "w", encoding="utf-8").write(css)
urls = [l.split()[1] for l in open("docs/bench/corpus-crux-trend.txt") if l.strip() and not l.startswith("#") and len(l.split()) >= 2]
pairs = [(u, hashlib.md5(u.encode()).hexdigest()[:10]) for u in urls]
with ThreadPoolExecutor(4) as ex: list(ex.map(one, pairs))
print(len(os.listdir(out)), "css files")
