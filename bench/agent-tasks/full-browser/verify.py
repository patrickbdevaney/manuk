"""FL.A1 verify conditions. A flow passes iff its spec holds on what the SERVER logged (L), the text the agent read at its
`read` steps (T) and the files the browser saved (X['dl'] = {name: sha256}). No model, no clock. spec -> (ok, reason)."""
import hashlib, server
FILES = {"a.txt": b"hello upload 1\n", "b.bin": bytes(range(256)) * 4}
sha = lambda b: hashlib.sha256(b).hexdigest()
DL = {"report.csv": sha(b"id,name\n1,manuk\n2,agent\n"), "secure.txt": sha(b"secret-report-4410\n"),
      "notes.txt": sha(b"blob-made-8812\n"), "doc.pdf": sha(server.pdf_bytes("manuk-pdf-token-5521"))}

def _posts(L, path): return [e for e in L if e["method"] == "POST" and e["path"] == path]
def _kv(s): return dict(p.split("=", 1) for p in s.split(","))

def check(spec, fid, L, T, X):
    name, _, arg = spec.partition(":")
    ck = f"pref_{fid}"; sid = f"sid_{fid}"
    shows = [e for e in L if e["path"].startswith("show")]
    if name == "cookie_after_restart":
        ok = any(e["cookie"].get(ck) == "blue" for e in shows) and "pref=[blue]" in T.get("show", "")
        return ok, f"show cookie={[e['cookie'].get(ck) for e in shows]} text={T.get('show','')[:60]!r}"
    if name == "session_cookie_dropped":
        ok = any(e["path"].startswith("set") for e in L) and "pref=[NONE]" in T.get("show", "")
        return ok, f"text={T.get('show','')[:60]!r}"
    if name == "ls_after_restart":
        v = [e["q"].get("v") for e in L if e["path"] == "b/ls"]
        return "kept-4471" in v, f"ls reports={v}"
    if name == "reused_login":
        lp = _posts(L, "login"); acct = [e for e in L if e["path"] == "account"]
        ok = len(lp) == 1 and "Welcome alice" in T.get("acct", "") and bool(acct and acct[-1]["cookie"].get(sid))
        return ok, f"login_posts={len(lp)} text={T.get('acct','')[:50]!r}"
    if name == "two_sites_separate":
        ok = "pref=[main-one]" in T.get("main", "") and "pref=[alt-two]" in T.get("alt", "")
        return ok, f"main={T.get('main','')[:40]!r} alt={T.get('alt','')[:40]!r}"
    if name == "logout_persisted":
        ok = any(e["path"] == "logout" for e in L) and "Please log in" in T.get("acct", "")
        return ok, f"text={T.get('acct','')[:50]!r}"
    if name == "login_ok": return "Welcome alice" in T.get("acct", ""), f"text={T.get('acct','')[:50]!r}"
    if name == "login_retry":
        ok = len(_posts(L, "login")) == 2 and "Invalid" in T.get("err", "") and "Welcome alice" in T.get("acct", "")
        return ok, f"posts={len(_posts(L,'login'))} err={T.get('err','')[:30]!r}"
    if name == "csrf_ok": return bool(_posts(L, "submit")) and "Saved" in T.get("saved", ""), f"text={T.get('saved','')[:40]!r}"
    if name == "next_redirect": return "gold-7731" in T.get("private", ""), f"text={T.get('private','')[:50]!r}"
    if name == "lax_link":
        ok = any(e["host"] == "localhost" and e["cookie"].get(ck) == "lax-1" for e in shows)
        return ok, f"show hosts/cookies={[(e['host'], e['cookie'].get(ck)) for e in shows]}"
    if name == "logged_out":
        return any(e["path"] == "logout" for e in L) and "Please log in" in T.get("acct", ""), f"text={T.get('acct','')[:50]!r}"
    if name == "field":
        k, v = arg.split("=", 1); p = _posts(L, "post")
        return any(e["fields"].get(k) == v for e in p), f"posts={[e['fields'] for e in p]}"
    if name == "fields":
        want = _kv(arg); p = _posts(L, "post")
        return any(all(e["fields"].get(k) == v for k, v in want.items()) for e in p), f"posts={[e['fields'] for e in p]}"
    if name == "field_nl":
        p = _posts(L, "post"); v = p[-1]["fields"].get(arg, "") if p else ""
        return "line one" in v and "line two" in v and "\n" in v.replace("\r\n", "\n"), f"msg={v!r}"
    if name == "one_post":
        k, v = arg.split("=", 1); p = _posts(L, "post")
        return len(p) == 1 and p[0]["fields"].get(k) == v, f"posts={[e['fields'] for e in p]}"
    if name == "prg": return "Thanks Grace" in T.get("done", ""), f"text={T.get('done','')[:40]!r}"
    if name == "uploaded":
        files, _, extra = arg.partition("+field:")
        want = files.split(","); ups = _posts(L, "upload")
        got = {f["name"]: f["sha"] for e in ups for f in e["files"]}
        ok = set(got) == set(want) and all(got[n] == sha(FILES[n]) for n in want)
        if ok and extra:
            k, v = extra.split("=", 1); ok = any(e["fields"].get(k) == v for e in ups)
        return ok, f"got={ {n: s[:8] for n, s in got.items()} }"
    if name == "downloaded":
        have = X["dl"].get(arg)
        return have == DL[arg], f"saved={ {n: s[:8] for n, s in X['dl'].items()} } want={DL[arg][:8]}"
    if name == "beacon": return any(e["path"] == f"b/{arg}" for e in L), f"beacons={sorted({e['path'] for e in L if e['path'].startswith('b/')})}"
    if name == "beacon_host":
        ev, host = arg.split("=", 1); return any(e["path"] == f"b/{ev}" and e["host"] == host for e in L), f"hosts={[(e['path'], e['host']) for e in L if e['path'].startswith('b/')]}"
    if name == "beacon_v":
        ev, v = arg.split("=", 1); got = [e["q"].get("v") for e in L if e["path"] == f"b/{ev}"]
        return v in got, f"{ev}={got}"
    if name == "text":
        k, s = arg.split(":", 1); return s in T.get(k, ""), f"{k}={T.get(k,'')[:80]!r}"
    if name == "text2":
        bad = [p for p in arg.split(";") if p.split(":", 1)[1] not in T.get(p.split(":", 1)[0], "")]
        return not bad, f"missing={bad} T={ {k: v[:40] for k, v in T.items()} }"
    return False, f"unknown spec {spec}"
