"""FL.A7.b.a.a.a step 2: replay a captured failing request, optionally removing one tool schema; prints outcome per call.
usage: a7baaa_replay.py BAD.json OUT.tsv REPS [tool ...|--baseline|--all]   (counts every request it sends)"""
import json, os, sys, time, urllib.request, urllib.error
sys.path.append(os.path.dirname(os.path.abspath(__file__)))
import a6
bad = json.load(open(sys.argv[1])); out = sys.argv[2]; reps = int(sys.argv[3]); sel = sys.argv[4:]
names = [t["function"]["name"] for t in bad["body"]["tools"]]
variants = [None] if sel == ["--baseline"] else (names if sel == ["--all"] else sel)
keys = [a6.key(f"GROQ_API_KEY_{n}") for n in (8, 2, 7)]; sent = 0
def once(body):
    global sent
    k = keys[sent // 60 % 3]; sent += 1
    req = urllib.request.Request(a6.URL, json.dumps(body).encode(), {"Content-Type": "application/json", "Authorization": f"Bearer {k}", "User-Agent": "a6-bench/1"})
    for i in range(5):
        try:
            with urllib.request.urlopen(req, timeout=120) as r:
                m = json.load(r)["choices"][0]["message"]; return "ok", (m.get("tool_calls") or [{}])[0].get("function", {}).get("name", "text")
        except urllib.error.HTTPError as e:
            if e.code == 400: return "400", e.read()[:60].decode("latin1")
            if e.code in (429, 500, 502, 503): time.sleep(min(2 ** i * 3, 30)); sent += 1; continue
            return str(e.code), ""
    return "ratelimited", ""
for v in variants:
    body = json.loads(json.dumps(bad["body"]))
    if v: body["tools"] = [t for t in body["tools"] if t["function"]["name"] != v]
    for r in range(reps):
        st, info = once(body)
        open(out, "a").write(f"{v or 'baseline'}\t{r+1}\t{st}\t{info}\n"); print(v or "baseline", r + 1, st, info, flush=True)
        time.sleep(7)  # TPM 8000: one ~5k-token request per ~7 s
print("requests sent", sent)
