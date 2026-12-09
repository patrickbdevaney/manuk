#!/usr/bin/env python3 -I
"""Group /tmp/live.txt (livealloc.c dump) by holder: first matching keyword in the symbolised stack. Usage: livealloc_holders.py [exe]"""
import collections, subprocess, sys
exe = sys.argv[1] if len(sys.argv) > 1 else "/tmp/tgt-sym/release/manuk-mcp"
HOLD = [("FontContext>::new", "fonts: FontContext::new (fontdb scan)"), ("FeatureStore", "swash shaper feature stores"), ("fontdb", "fonts: fontdb"), ("swash", "swash/shaping"), ("SharedImmutableStringsCache", "SpiderMonkey source strings cache"),
        ("js::frontend", "SpiderMonkey parser/bytecode (preludes)"), ("js::jit", "SpiderMonkey JIT/IC"), ("InitSelfHosted", "SpiderMonkey self-hosted"), ("js::", "SpiderMonkey other (realm/atoms/shapes)"), ("style::", "stylo"), ("manuk_style", "UA sheet/stylo"),
        ("manuk_layout", "layout"), ("manuk_dom", "DOM"), ("tokio", "tokio"), ("manuk_", "other manuk")]
agg = collections.Counter(); cnt = collections.Counter(); ent = []
for l in open("/tmp/live.txt"):
    if l.startswith("TOTAL"): continue
    f = l.split(); ent.append((int(f[0]), [x.split(":")[1] for x in f[1:] if x.startswith("manuk-mcp:")]))
addrs = sorted({a for _, al in ent for a in al}); sym = {}
for i in range(0, len(addrs), 500):
    ch = addrs[i:i+500]; out = subprocess.run(["addr2line", "-C", "-f", "-e", exe] + ch, capture_output=True, text=True).stdout.splitlines()[::2]
    sym.update(zip(ch, out))
for sz, al in ent:
    st = " | ".join(sym.get(a, "") for a in al); h = "unattributed"
    for k, name in HOLD:
        if k in st: h = name; break
    agg[h] += sz; cnt[h] += 1
tot = sum(agg.values())
for h, v in agg.most_common(): print(f"{v/1024:8.0f} KB  {cnt[h]:4d} allocs  {h}")
print(f"{tot/1024:8.0f} KB  total live allocations >=2 KB")
