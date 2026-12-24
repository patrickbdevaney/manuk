"""FL.A7.b.a.a.a step 1: run a6 seq unchanged, but save the full request body of every provider HTTP 400 to OUT/bad-N.json
(the earlier run kept only passing trajectories, so the failing histories did not exist to replay)."""
import json, os, sys
sys.path.append(os.path.dirname(os.path.abspath(__file__)))
import a6
OUT = os.environ["A7_CAP_OUT"]; os.makedirs(OUT, exist_ok=True); _chat = a6.chat; n = [0]
def chat(k, body, retries=6):
    try: return _chat(k, body, retries)
    except a6.Infra as e:
        if "http 400" in str(e):
            n[0] += 1; json.dump(dict(error=str(e), body=body), open(os.path.join(OUT, f"bad-{os.getpid()}-{n[0]}.json"), "w"))
        raise
a6.chat = chat
a6.main()
