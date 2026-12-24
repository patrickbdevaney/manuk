#!/usr/bin/env python3
"""FL.S1.b.a gate: the same scripted MCP tool calls through `manuk-mcp` with and without MANUK_ISOLATE=1.

  isolate_parity.py [--mutate | --mutate=storage|tabs|webmcp|human] [--bin PATH]

Three flows, each driven by the SAME JSON-RPC calls against both modes, handles resolved from each mode's own output
(by role and name, never copied across): (1) two sites (127.0.0.1 and localhost): a cross-site link, a same-site link,
back, a cross-site GET form, a cross-site POST form; (2) suite task F01 (login, read the balance) against the committed
fixtures; (3) the screenshot is a PNG. The tool-result transcripts must be byte-identical, and the isolated run must have
a `manuk-renderer` child process (the renderer-pid check) while the in-process run has none.

FL.S1.b.a.a adds three flows on the same site server: (4) a storage_state round trip (a Set-Cookie and a localStorage
write, export, export to a file, import it back, export again); (5) a popup tab (`window.open` from a click, `tabs`
list / switch / close); (6) a WebMCP page (a registered tool and a form: `webmcp_list`, `webmcp_call`). Each flow also
asserts its transcript holds the feature's substance (the cookie, two tabs, the tool), so two identical error
transcripts cannot pass. `--mutate=<feature>` drops that one feature from the isolated backend
(MANUK_ISOLATE_MUTATE): the transcripts must diverge, exit 1.

FL.S1.b.a.a.a adds (7): a human_turn over a shell handoff socket (MANUK_HANDOFF_SOCKET; a stub shell in this script
answers `handoff` with an `eval` that signs in, then `resume`): `handoff`, `observe`. Both modes must serve it with
identical transcripts; --mutate=human makes the isolated backend drop the human's eval.

--mutate runs the isolated flows with the backend left in-process (MANUK_ISOLATE unset on the "isolated" arm): the
renderer-pid check must fail, so the exit status is 1 (the red control)."""
import json, os, re, socket, subprocess, sys, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, HERE)
import fixtures  # noqa: E402


def two_sites():
    port = [0]

    class H(BaseHTTPRequestHandler):
        def log_message(self, *a):
            pass

        def do_POST(self):
            n = int(self.headers.get("content-length") or 0)
            self.out(self.path, self.rfile.read(n).decode())

        def do_GET(self):
            self.out(self.path, "")

        def out(self, path, body_in):
            a, b = f"http://127.0.0.1:{port[0]}", f"http://localhost:{port[0]}"
            p = path.split("?")[0]
            extra = []
            if p == "/b":
                html = f'<html><head><title>site B</title></head><body><h1>Site B</h1><p>Code 4711.</p><a href=/b2>Same site</a> <a href="{a}/">Back to A</a></body></html>'
            elif p == "/b2":
                html = "<html><head><title>site B two</title></head><body><h1>Site B page two</h1></body></html>"
            elif p == "/search":
                html = f'<html><head><title>results</title></head><body><h1>B results</h1><p>query {path.split("?", 1)[-1]}</p></body></html>'
            elif p == "/post":
                html = f"<html><head><title>posted</title></head><body><h1>B posted</h1><p>body [{body_in}]</p></body></html>"
            elif p == "/store":
                html = ("<html><head><title>store</title></head><body><h1>Stored</h1>"
                        "<script>localStorage.setItem('theme','dark');</script></body></html>")
                extra = [("set-cookie", "sid=abc123; Path=/")]
            elif p == "/gate":
                html = ("<html><head><title>Gate</title></head><body><main id=m><h1>Sign in required</h1></main>"
                        "<script>window.signin=function(){document.getElementById('m').innerHTML="
                        "'<h1>Welcome back, Pat</h1><a href=/acct>Account settings</a>';};</script></body></html>")
            elif p == "/popup":
                html = ("<html><head><title>opener</title></head><body><h1>Opener</h1>"
                        "<button onclick=\"window.open('/popup2')\">Open popup</button></body></html>")
            elif p == "/popup2":
                html = "<html><head><title>popup</title></head><body><h1>Popup page</h1><p>Hello from the popup.</p></body></html>"
            elif p == "/webmcp":
                html = ("<html><head><title>webmcp</title></head><body><h1>Tools</h1>"
                        "<form action=/search><label for=q>Query</label><input id=q name=q type=text>"
                        "<input type=submit value=Go></form>"
                        "<script>navigator.modelContext.registerTool({name:'ping',description:'Ping',"
                        "inputSchema:{type:'object',properties:{}},execute:async()=>'pong'});</script></body></html>")
            else:
                html = (f'<html><head><title>site A</title></head><body><h1>Site A</h1><a href="{b}/b">Go to B</a>'
                        f'<form action="{b}/search"><label for=n>Name</label><input id=n name=q type=text><input type=submit value=Find></form>'
                        f'<form method=post action="{b}/post"><label for=m>Note</label><input id=m name=note type=text>'
                        f'<input type=submit value=Send></form></body></html>')
            data = html.encode()
            self.send_response(200)
            self.send_header("content-type", "text/html")
            self.send_header("content-length", str(len(data)))
            for k, v in extra:
                self.send_header(k, v)
            self.end_headers()
            self.wfile.write(data)

    srv = ThreadingHTTPServer(("127.0.0.1", 0), H)
    port[0] = srv.server_address[1]
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    return port[0]


class Mcp:
    def __init__(self, exe, isolate, mutate=None, sock=None):
        env = dict(os.environ, MANUK_BACKEND="engine")
        env.pop("MANUK_HANDOFF_SOCKET", None)
        if sock:
            env["MANUK_HANDOFF_SOCKET"] = sock
        env.pop("MANUK_ISOLATE", None)
        env.pop("MANUK_ISOLATE_MUTATE", None)
        if mutate:
            env["MANUK_ISOLATE_MUTATE"] = mutate
        if isolate:
            env["MANUK_ISOLATE"] = "1"
        self.p = subprocess.Popen([exe, "--backend", "engine"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.DEVNULL, text=True, env=env)
        self.id = 0
        self.rpc("initialize", {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}})
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})
        self.log = []

    def send(self, m):
        self.p.stdin.write(json.dumps(m) + "\n")
        self.p.stdin.flush()

    def rpc(self, method, params):
        self.id += 1
        self.send({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params})
        while True:
            line = self.p.stdout.readline()
            if not line:
                raise RuntimeError("server closed stdout")
            v = json.loads(line)
            if v.get("id") == self.id:
                return v

    def tool(self, tool_name, **args):
        name = tool_name
        r = self.rpc("tools/call", {"name": name, "arguments": args})["result"]
        blocks = r.get("content", [])
        text = "\n".join(b.get("text", "") if b.get("type") == "text" else f"<{b.get('type')} {len(b.get('data', ''))}b>" for b in blocks)
        self.log.append(f"## {name} {json.dumps(args, sort_keys=True)}{' ERROR' if r.get('isError') else ''}\n{text}")
        return text

    def webmcp_tools(self):
        """The `webmcp_*` entries of tools/list: how a client sees a page's WebMCP tools."""
        r = self.rpc("tools/list", {})["result"]["tools"]
        names = sorted(t["name"] for t in r if t["name"].startswith("webmcp_"))
        self.log.append("## tools/list webmcp\n" + "\n".join(names))

    def renderers(self):
        n = 0
        for d in os.listdir("/proc"):
            if d.isdigit():
                try:
                    st = open(f"/proc/{d}/stat").read()
                    comm = st[st.index("(") + 1:st.rindex(")")]
                    ppid = int(st[st.rindex(")") + 2:].split()[1])
                except (OSError, ValueError):
                    continue
                if ppid == self.p.pid and comm.startswith("manuk-renderer"):
                    n += 1
        return n

    def close(self):
        self.p.kill()
        self.p.wait()


def handle(text, needle):
    for line in text.splitlines():
        if needle in line:
            m = re.search(r"\[(h\d+)\]", line)
            if m:
                return m.group(1)
    raise SystemExit(f"no handle for {needle!r} in:\n{text}")


def flow_sites(c, port):
    t = c.tool("navigate", url=f"http://127.0.0.1:{port}/")
    t = c.tool("act", handle=handle(t, "Go to B"), action="click")
    t = c.tool("observe")
    c.tool("act", handle=handle(t, "Same site"), action="click")
    c.tool("observe")
    t = c.tool("back")
    t = c.tool("back")
    t = c.tool("observe")
    c.tool("type", handle=handle(t, "Name"), text="ada", submit=True)
    c.tool("extract")
    c.tool("back")
    t = c.tool("observe")
    c.tool("type", handle=handle(t, "Note"), text="hello")
    t = c.tool("observe")
    c.tool("act", handle=handle(t, "Send"), action="click")
    c.tool("extract")


def flow_f01(c, base):
    t = c.tool("navigate", url=f"{base}/login")
    c.tool("type", handle=handle(t, "User"), text="alice")
    t = c.tool("observe")
    c.tool("type", handle=handle(t, "Password"), text="wonderland")
    t = c.tool("observe")
    sub = [l for l in t.splitlines() if "button" in l]
    c.tool("act", handle=re.search(r"\[(h\d+)\]", sub[0]).group(1), action="click")
    c.tool("extract")
    c.tool("screenshot")


def flow_storage(c, port, tmp):
    c.tool("navigate", url=f"http://127.0.0.1:{port}/store")
    c.tool("storage_state", action="export")
    f = os.path.join(tmp, "state.json")
    c.tool("storage_state", action="export", path=f)
    c.tool("storage_state", action="import", path=f)
    c.tool("storage_state", action="export")


def flow_popup(c, port):
    t = c.tool("navigate", url=f"http://127.0.0.1:{port}/popup")
    c.tool("act", handle=handle(t, "Open popup"), action="click")
    c.tool("tabs", action="list")
    c.tool("tabs", action="switch", index=2)
    c.tool("extract")
    c.tool("tabs", action="list")
    c.tool("tabs", action="close", index=2)
    c.tool("tabs", action="list")
    c.tool("extract")


def flow_webmcp(c, port):
    c.tool("navigate", url=f"http://127.0.0.1:{port}/webmcp")
    c.tool("observe")
    c.webmcp_tools()
    c.tool("webmcp_ping")


def shell_stub(path):
    """A stand-in shell: accepts the one connection, answers the handoff with the human's sign-in, then Resume."""
    l = socket.socket(socket.AF_UNIX)
    l.bind(path)
    l.listen(1)

    def serve():
        s, _ = l.accept()
        f = s.makefile("rw")
        f.readline()
        f.write(json.dumps({"type": "eval", "js": "window.signin()"}) + "\n")
        f.write(json.dumps({"type": "resume"}) + "\n")
        f.flush()
        time.sleep(30)
    threading.Thread(target=serve, daemon=True).start()


def flow_human(c, port):
    c.tool("navigate", url=f"http://127.0.0.1:{port}/gate")
    c.tool("handoff", reason="log in", timeout_ms=5000)
    c.tool("observe")


def run(exe, isolate, mutate=None):
    import tempfile
    port = two_sites()
    srv, base = fixtures.serve()
    tmp = tempfile.mkdtemp(prefix="isoparity")
    sock = os.path.join(tmp, "shell.sock")
    shell_stub(sock)
    c = Mcp(exe, isolate, mutate, sock)
    try:
        flow_sites(c, port)
        flow_f01(c, base)
        flow_storage(c, port, tmp)
        flow_popup(c, port)
        flow_webmcp(c, port)
        flow_human(c, port)
        n = c.renderers()
    finally:
        c.close()
        srv.shutdown()
    # Ports differ between runs; the pages' own text does not.
    norm = "\n".join(c.log).replace(str(port), "PORT").replace(base.rsplit(":", 1)[1], "FPORT").replace(tmp, "TMP")
    return norm, n


def main():
    exe = os.path.join(ROOT, "target/release/manuk-mcp")
    if "--bin" in sys.argv:
        exe = sys.argv[sys.argv.index("--bin") + 1]
    feat = next((a.split("=", 1)[1] for a in sys.argv if a.startswith("--mutate=")), None)
    mutate = "--mutate" in sys.argv
    plain, n_plain = run(exe, False)
    iso, n_iso = run(exe, not mutate, feat)
    ok = True
    # Substance: each new flow must have actually exercised its feature (identical errors are not parity).
    for what, needle in (("storage_state round trip", '"name": "sid"'), ("storage_state localStorage", '"theme"'),
                         ("popup tab", "opened tab 2"), ("tabs list of two", "  2: popup"),
                         ("webmcp tool", "webmcp_ping\n"), ("webmcp call", "pong"), ("human turn", "Welcome back, Pat")):
        if needle not in plain:
            ok = False
            print(f"FAIL: the in-process transcript has no {what} ({needle!r}): the flow is vacuous")
    if plain != iso:
        ok = False
        a, b = plain.splitlines(), iso.splitlines()
        for i, (x, y) in enumerate(zip(a, b)):
            if x != y:
                print(f"FIRST DIFF at line {i}:\n  in-process: {x}\n  isolated:   {y}")
                break
        else:
            print(f"transcripts differ in length: {len(a)} vs {len(b)}")
    else:
        print(f"transcripts identical: {len(plain.splitlines())} lines, {plain.count('## ')} tool calls")
    print(f"renderer children: in-process={n_plain} isolated-arm={n_iso}")
    if n_plain != 0:
        ok = False
        print("FAIL: the in-process run has a renderer child")
    if n_iso < 2:
        ok = False
        print("FAIL: the isolated run has fewer than 2 renderer children (two sites need two renderers)")
    print("PASS" if ok else "FAIL")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
