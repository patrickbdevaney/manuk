#!/usr/bin/env python3 -I
"""FL.D1: what a live release manuk-mcp agent holds after one navigate, by component.
Per run: thread count by name, stack mappings, PSS split (binary text/rodata, anon heap, stacks, libs)."""
import sys, os, re, json, subprocess, time, collections, http.server, threading
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
sys.path.insert(0, os.path.join(ROOT, "bench/conc"))
import harness
BIN = harness.mcp_bin()
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(s):
        b = b"<html><body><h1>hi</h1><a href='/x'>x</a><button onclick='1'>b</button></body></html>"
        s.send_response(200); s.send_header("Content-Type", "text/html"); s.send_header("Content-Length", str(len(b))); s.end_headers(); s.wfile.write(b)
    def log_message(*a): pass
srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H); threading.Thread(target=srv.serve_forever, daemon=True).start()
url = "http://127.0.0.1:%d/" % srv.server_port
def smaps(pid):
    cat = collections.Counter(); cur = None
    for l in open(f"/proc/{pid}/smaps"):
        m = re.match(r"^[0-9a-f]+-[0-9a-f]+ (\S+) \S+ \S+ \d+\s*(.*)$", l)
        if m: cur = (m.group(1), m.group(2)); continue
        if l.startswith("Pss:"):
            kb = int(l.split()[1]); perm, name = cur
            if name.startswith("[stack") or perm == "---p": k = "stack/guard"
            elif name == "[heap]": k = "malloc [heap]"
            elif name.endswith("manuk-mcp") or "manuk-mcp" in name: k = "binary " + perm
            elif name.startswith("/"): k = "other file-backed"
            elif name == "": k = "anon (arenas, JS heap, thread stacks)"
            else: k = name
            cat[k] += kb
    return cat
rows = []
for run in range(1, 4):
    c = harness.Stdio([BIN, "--backend", "engine"]); c.hello()
    c.tool("navigate", {"url": url}); c.tool("navigate", {"url": url}); time.sleep(0.3)
    pid = c.p.pid
    th = collections.Counter(open(f"/proc/{pid}/task/{t}/comm").read().strip() for t in os.listdir(f"/proc/{pid}/task"))
    pss = smaps(pid); tot = sum(pss.values())
    rss = int([l for l in open(f"/proc/{pid}/status") if l.startswith("VmRSS")][0].split()[1])
    rows.append((run, len(th), dict(th), dict(pss), tot, rss))
    c.p.kill()
    print("run", run, "threads", sum(th.values()), dict(th), "PSS_kB", tot, "RSS_kB", rss); print("   ", dict(pss))
with open(sys.argv[1], "w") as f:
    f.write("# chrome_ver=%s; release manuk-mcp --backend engine after 2 navigates of a 90-byte page (loopback), N=1\n" % os.environ.get("MANUK_CHROME_PIN", "145.0.7632.116"))
    f.write("run\tthreads\tpss_kb\trss_kb\tthread_names\tpss_by_component_kb\n")
    for r in rows: f.write("%d\t%d\t%d\t%d\t%s\t%s\n" % (r[0], r[1], r[4], r[5], json.dumps(r[2]), json.dumps(r[3])))
