"""FL.A1 fixture server: every flow lives under /f/<ID>/ ; every request is logged so a flow is verified by what the
SERVER saw the browser do (never by what the agent said). Stdlib only. Hosts 127.0.0.1 and localhost are two sites."""
import gzip, hashlib, http.server, json, re, threading, time, urllib.parse
from email.parser import BytesParser
from email.policy import HTTP

PAGES = {}     # "/f/ID/..." -> (content_type, body_bytes_or_str, extra_headers)
LOG = []       # [{id, host, method, path, q, cookie, fields, files, n}]
SESS = {}      # sid -> user
LOCK = threading.Lock()
BIGDL = bytes((i * 31 + 7) % 251 for i in range(2 * 1024 * 1024))

def pdf_bytes(text):
    """A one-page PDF whose single text run is `text` (hand-built, valid xref)."""
    objs = ["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 144] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>"]
    stream = f"BT /F1 18 Tf 20 70 Td ({text}) Tj ET"
    objs.append(f"<< /Length {len(stream)} >>\nstream\n{stream}\nendstream")
    objs.append("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
    out, offs = b"%PDF-1.4\n", []
    for i, o in enumerate(objs, 1):
        offs.append(len(out)); out += f"{i} 0 obj\n{o}\nendobj\n".encode()
    x = len(out)
    out += f"xref\n0 {len(objs)+1}\n0000000000 65535 f \n".encode()
    for o in offs: out += f"{o:010d} 00000 n \n".encode()
    out += f"trailer\n<< /Size {len(objs)+1} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n".encode()
    return out

def reset(fid):
    with LOCK: LOG[:] = [e for e in LOG if e["id"] != fid]
def events(fid):
    with LOCK: return [e for e in LOG if e["id"] == fid]

def make_handler(port):
    class H(http.server.BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"
        def log_message(s, *a): pass
        def _send(s, code, ctype, body, headers=()):
            if isinstance(body, str): body = body.encode()
            body = body.replace(b"@ALT@", f"http://localhost:{port}".encode()).replace(b"@MAIN@", f"http://127.0.0.1:{port}".encode()) if ctype.startswith(("text/", "application/json")) else body
            s.send_response(code); s.send_header("Content-Type", ctype); s.send_header("Content-Length", str(len(body)))
            for k, v in headers:
                s.send_header(k, v)
            s.send_header("Connection", "close"); s.end_headers()
            if s.command != "HEAD": s.wfile.write(body)
            s.close_connection = True
        def _cookies(s):
            return dict(p.split("=", 1) for p in (s.headers.get("Cookie") or "").split("; ") if "=" in p)
        def handle_any(s):
            u = urllib.parse.urlsplit(s.path); path = u.path; q = dict(urllib.parse.parse_qsl(u.query))
            m = re.match(r"^/f/([A-Z]\d\d)/(.*)$", path)
            body = b""
            n = int(s.headers.get("Content-Length") or 0)
            if n: body = s.rfile.read(n)
            fields, files = {}, []
            ct = s.headers.get("Content-Type", "")
            if body and ct.startswith("application/x-www-form-urlencoded"):
                fields = dict(urllib.parse.parse_qsl(body.decode("utf-8", "replace"), keep_blank_values=True))
            elif body and ct.startswith("multipart/form-data"):
                msg = BytesParser(policy=HTTP).parsebytes(b"Content-Type: " + ct.encode() + b"\r\n\r\n" + body)
                for part in msg.iter_parts():
                    name = part.get_param("name", header="content-disposition"); fn = part.get_filename()
                    data = part.get_payload(decode=True) or b""
                    if fn is not None: files.append({"field": name, "name": fn, "sha": hashlib.sha256(data).hexdigest(), "n": len(data)})
                    else: fields[name] = data.decode("utf-8", "replace")
            elif body and ct.startswith("application/json"):
                try: fields = json.loads(body)
                except Exception: pass
            fid = m.group(1) if m else "-"; rest = m.group(2) if m else path
            ck = s._cookies(); host = (s.headers.get("Host") or "").split(":")[0]
            ev = {"id": fid, "host": host, "method": s.command, "path": rest, "q": q, "cookie": ck, "fields": fields, "files": files,
                  "n": len(body), "origin": s.headers.get("Origin", ""), "sec_site": s.headers.get("Sec-Fetch-Site", ""), "t": time.time()}
            with LOCK: LOG.append(ev)
            if not m:
                return s._send(404, "text/plain", "not found")
            return route(s, fid, rest, q, fields, ck, ev, port)
        do_GET = do_POST = do_HEAD = do_PUT = do_OPTIONS = handle_any
    return H

def route(s, fid, rest, q, fields, ck, ev, port):
    sid_name = f"sid_{fid}"
    # --- generic beacon: /f/ID/b/<event>?v=... -> 1x1 gif
    if rest.startswith("b/"):
        return s._send(200, "image/gif", b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff!\xf9\x04\x01\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;", [("Cache-Control", "no-store"), ("Access-Control-Allow-Origin", "*")])
    # --- cookies
    if rest == "set":
        kind = q.get("kind", "persist"); v = q.get("v", "blue")
        h = [("Set-Cookie", f"pref_{fid}={v}; Path=/f/{fid}/" + ("; Max-Age=3600" if kind == "persist" else "") + ("; SameSite=Lax" if q.get("lax") else ""))]
        return s._send(200, "text/html", f"<title>set</title><p>cookie set {v}</p>", h)
    if rest == "show":
        v = ck.get(f"pref_{fid}", "NONE")
        return s._send(200, "text/html", f"<title>show</title><p id=v>pref=[{v}] host={ev['host']}</p>")
    # --- auth
    if rest == "login" and ev["method"] == "POST":
        f = ev["fields"]; nxt = q.get("next") or f.get("next") or "account"
        if f.get("csrf") is not None and f.get("csrf") != "tok-" + fid:
            return s._send(403, "text/html", "<p>bad csrf</p>")
        if f.get("user") == "alice" and f.get("pass") == "wonderland":
            tok = hashlib.sha256(f"{fid}{time.time()}".encode()).hexdigest()[:24]; SESS[tok] = "alice"
            age = "; Max-Age=3600" if f.get("remember") in ("on", "1") else ""
            return s._send(302, "text/html", "", [("Location", nxt), ("Set-Cookie", f"{sid_name}={tok}; Path=/f/{fid}/; HttpOnly; SameSite=Lax{age}")])
        return s._send(401, "text/html", "<title>login</title><p>Invalid credentials</p><form method=post action=login><label>User <input name=user></label><label>Password <input type=password name=pass></label><button>Sign in</button></form>")
    if rest == "logout":
        return s._send(302, "text/html", "", [("Location", "account"), ("Set-Cookie", f"{sid_name}=; Path=/f/{fid}/; Max-Age=0")])
    def authed(): return SESS.get(ck.get(sid_name))
    if rest == "account":
        if authed(): return s._send(200, "text/html", "<title>acct</title><h1>Welcome alice</h1><a href=logout>Log out</a><a href=private>Private</a>")
        return s._send(401, "text/html", "<title>acct</title><p>Please log in</p>")
    if rest == "private":
        if authed(): return s._send(200, "text/html", "<title>private</title><p>Private data: gold-7731</p>")
        return s._send(302, "text/html", "", [("Location", "index?next=private")])
    if rest == "csrf":
        return s._send(200, "text/html", f"<title>csrf</title><form method=post action=submit><input type=hidden name=csrf value='tok-{fid}'><label>Note <input name=note></label><button>Save</button></form>")
    if rest == "submit" and ev["method"] == "POST":
        ok = ev["fields"].get("csrf") == "tok-" + fid
        return s._send(200 if ok else 403, "text/html", "<p>Saved</p>" if ok else "<p>bad csrf</p>")
    # --- forms
    if rest == "post" and ev["method"] == "POST":
        return s._send(200, "text/html", "<title>posted</title><p>received " + ", ".join(f"{k}={v}" for k, v in ev["fields"].items()) + "</p>")
    if rest == "prg" and ev["method"] == "POST":
        return s._send(303, "text/html", "", [("Location", "done?name=" + urllib.parse.quote(ev["fields"].get("name", "")))])
    if rest == "done":
        return s._send(200, "text/html", f"<title>done</title><p>Thanks {q.get('name','')}</p>")
    # --- upload
    if rest == "upload" and ev["method"] == "POST":
        return s._send(200, "text/html", "<title>up</title><p>uploaded " + ", ".join(f["name"] for f in ev["files"]) + "</p>")
    # --- downloads
    if rest == "dl/report.csv":
        return s._send(200, "text/csv", "id,name\n1,manuk\n2,agent\n", [("Content-Disposition", 'attachment; filename="report.csv"')])
    if rest == "dl/secure.txt":
        if not authed(): return s._send(401, "text/plain", "no")
        return s._send(200, "application/octet-stream", "secret-report-4410\n", [("Content-Disposition", 'attachment; filename="secure.txt"')])
    if rest == "dl/big.bin":
        return s._send(200, "application/octet-stream", BIGDL, [("Content-Disposition", 'attachment; filename="big.bin"')])
    if rest == "dl/doc.pdf":
        return s._send(200, "application/pdf", pdf_bytes("manuk-pdf-token-5521"), [("Content-Disposition", 'attachment; filename="doc.pdf"')])
    # --- pdf
    if rest == "doc.pdf":
        return s._send(200, "application/pdf", pdf_bytes("manuk-pdf-token-5521"), [("Content-Disposition", 'inline; filename="doc.pdf"')])
    if rest == "secure.pdf":
        if not authed(): return s._send(401, "text/plain", "no")
        return s._send(200, "application/pdf", pdf_bytes("manuk-secure-pdf-9083"))
    # --- misc
    if rest == "r1": return s._send(301, "text/html", "", [("Location", "r2")])
    if rest == "r2": return s._send(302, "text/html", "", [("Location", "r3")])
    if rest == "r3": return s._send(200, "text/html", "<title>r3</title><p>redirect-end-3304</p>")
    if rest == "latin": 
        return s._send(200, "text/html; charset=ISO-8859-1", "<title>l</title><p>caf\xe9 cr\xe8me</p>".encode("latin-1"), [("Content-Encoding", "identity")])
    if rest == "gz":
        z = gzip.compress("<title>gz</title><p>gzip-body-6612 caf\u00e9</p>".encode())
        return s._send(200, "text/html; charset=utf-8", z, [("Content-Encoding", "gzip")])
    if rest == "items.json":
        return s._send(200, "application/json", json.dumps({"items": [f"item-{i}" for i in range(1, 6)]}), [("Access-Control-Allow-Origin", "*")])
    if rest == "suggest":
        qq = q.get("q", ""); return s._send(200, "application/json", json.dumps([w for w in ["manuk", "market", "maple", "zebra"] if w.startswith(qq)]))
    if rest == "save" and ev["method"] == "POST":
        return s._send(200, "application/json", json.dumps({"ok": True}))
    if rest == "events":
        return s._send(200, "text/event-stream", "".join(f"data: tick {i}\n\n" for i in range(1, 4)), [("Cache-Control", "no-store")])
    key = f"{fid}/{rest}"
    if key in PAGES:
        ctype, body, hdrs = PAGES[key]
        return s._send(200, ctype, body, list(hdrs))
    return s._send(404, "text/html", "<title>404</title><h1>Page not found</h1><p>nothing-here-404</p>")

def start(port=0):
    """-> (port, shutdown). One server answers both hosts (127.0.0.1 and localhost)."""
    import socketserver
    class TS(socketserver.ThreadingMixIn, http.server.HTTPServer): daemon_threads = True; allow_reuse_address = True
    srv = TS(("127.0.0.1", port), None)
    srv.RequestHandlerClass = make_handler(srv.server_address[1])
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    return srv.server_address[1], srv.shutdown
