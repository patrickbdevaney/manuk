"""FL.A7.b.a.a.a.a: replay a captured failing pw-proc request with the tool list SHUFFLED (same tools, seeded new order).
Green-ness is judged per history by the caller: a shuffle "clears" when the replay returns ok instead of 400.
usage: [A7_SHUF_KEYS='17 18'] a7baaa_shuffle.py BAD.json OUT.tsv REPS SEED   (counts every request it sends; prints 'requests sent N')
Each replay r uses permutation random.Random(SEED*1000+r); the unshuffled baseline is run first, once, so the
deterministic 400 is re-confirmed on the same key rotation. Writes one TSV row per request."""
import json, os, random, sys, time, urllib.request, urllib.error
sys.path.append(os.path.dirname(os.path.abspath(__file__)))
import a6
bad = json.load(open(sys.argv[1])); out = sys.argv[2]; reps = int(sys.argv[3]); seed = int(sys.argv[4])
keys = [a6.key(f"GROQ_API_KEY_{n}") for n in os.environ.get("A7_SHUF_KEYS", "8 2 7").split()]; sent = 0  # A7_SHUF_KEYS: key numbers, rotated every 60 requests
def once(body):
    global sent
    k = keys[sent // 60 % len(keys)]; sent += 1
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
def record(label, st, info):
    open(out, "a").write(f"{label}\t{st}\t{info}\n"); print(label, st, info, flush=True)
# baseline: original order, once (the captured history must still 400 with this key rotation)
body = json.loads(json.dumps(bad["body"]))
st, info = once(body); record("baseline", st, info); time.sleep(7)
for r in range(1, reps + 1):
    body = json.loads(json.dumps(bad["body"]))
    if not os.environ.get("A7_SHUF_OFF"): random.Random(seed * 1000 + r).shuffle(body["tools"])  # A7_SHUF_OFF=1: control, plain retries in the original order
    order = [t["function"]["name"] for t in body["tools"]]
    st, info = once(body); record(f"{'retry' if os.environ.get('A7_SHUF_OFF') else 'shuffle'}{r}:{','.join(order[:3])}...", st, info)
    time.sleep(7)  # TPM 8000: one ~5k-token request per ~7 s
print("requests sent", sent)
