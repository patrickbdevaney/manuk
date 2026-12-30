#!/usr/bin/env python3
"""FL.A6.d: replay the recorded engine-arm late-rep3 tool calls (docs/sprint/fl/a6/a6-traj.jsonl) on a fresh manuk-mcp,
with the model sleeps at scale 0, and time each wait_for. Two arms of ONE binary, interleaved: ctrl
(MANUK_MUTATE=wait-idle-off, the old behaviour) and change. PASS iff every control wait_for takes >= 14 s and every
change wait_for takes < 0.5 s and replies 'not present, page idle'. Usage: replay.py [reps]  (env MANUK_CHROME_PIN, MANUK_MCP_BIN)"""
import bisect, json, os, sys, threading, time  # stdlib bisect first: bench/conc/bisect.py shadows it
HERE = os.path.dirname(os.path.abspath(__file__)); ROOT = os.path.abspath(os.path.join(HERE, "../../../.."))
sys.path.insert(0, os.path.join(ROOT, "bench/conc")); import harness, fixtures

pin = harness.pin(); reps = int(sys.argv[1]) if len(sys.argv) > 1 else 3
traj = next(r["traj"] for l in open(os.path.join(ROOT, "docs/sprint/fl/a6/a6-traj.jsonl")) for r in [json.loads(l)]
            if (r["arm"], r["task"], r["rep"]) == ("engine-proc-full", "late", 3))
srv = fixtures.serve(); threading.Thread(target=srv.serve_forever, daemon=True).start(); base = f"http://127.0.0.1:{srv.server_address[1]}"
arm = harness.Arm("engine-proc-full", 1); ok = True
print("chrome_ver\tarm\trep\twait_for_s\tall_tools_s\treply")
for rep in range(1, reps + 1):
    for name in (["ctrl", "change"] if rep % 2 else ["change", "ctrl"]):
        cli = harness.Stdio(arm._cmd(), {"MANUK_MUTATE": "wait-idle-off" if name == "ctrl" else ""}); cli.hello()
        total = 0.0; waits = []
        for st in traj:
            for tool, args in st["calls"]:
                a = {k: v for k, v in json.loads(json.dumps(args).replace("{BASE}", base)).items() if k != "page"}
                t = time.time(); out, err = cli.tool(tool, a); dt = time.time() - t; total += dt
                if tool == "wait_for": waits.append((dt, out.replace("\n", " ")[:60]))
        cli.close()
        for dt, out in waits:
            print(f"{pin}\t{name}\t{rep}\t{dt:.3f}\t{total:.3f}\t{out}", flush=True)
            ok &= dt >= 14 if name == "ctrl" else (dt < 0.5 and out.startswith("not present, page idle"))
        ok &= bool(waits)
print("PASS" if ok else "FAIL"); sys.exit(0 if ok else 1)
