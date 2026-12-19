import sys, json, time, urllib.request, urllib.error



URL = "https://api.groq.com/openai/v1/chat/completions"
MODEL = "openai/gpt-oss-20b"
KEYS = [f"GROQ_API_KEY_{i}" for i in range(2, 19) if i != 6]
ENV = {}
for line in open("/home/patrickd/manuk/.env"):
    k, _, v = line.strip().partition("=")
    if k.startswith("GROQ_API_KEY_"): ENV[k] = v.strip().strip("'\"")
kidx = [0]
def post(body):
    for attempt in range(8):
        k = ENV[KEYS[kidx[0] % len(KEYS)]]
        req = urllib.request.Request(URL, json.dumps(body).encode(), {"Content-Type": "application/json", "Authorization": f"Bearer {k}", "User-Agent": "a6-bench/1"})
        try:
            with urllib.request.urlopen(req, timeout=120) as r:
                return 200, json.load(r)
        except urllib.error.HTTPError as e:
            b = e.read()
            if e.code == 429:
                kidx[0] += 1; time.sleep(min(float(e.headers.get("retry-after") or 4), 20)); continue
            if e.code == 401:
                kidx[0] += 1; continue
            return e.code, b.decode(errors="replace")[:400]
    return -1, "gave up"
