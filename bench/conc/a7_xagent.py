#!/usr/bin/env python3 -I
"""FL.A7: cross-agent prompt-prefix sharing, model-free. Agent A and agent B are two INDEPENDENT manuk-mcp processes doing the same
recorded task (tool calls from docs/sprint/fl/a6/a6-traj.jsonl, page ids taken from each process's own last observation, as a model
would copy them). Each turn builds the exact chat request a driver would send (tools + messages). B's request is scored against
everything A already sent: share of B's bytes that an ideal exact-prefix cache holding A's requests would serve. This is what N agents
sharing one inference server get from a prefix cache.
Usage: a7_xagent.py [--min PCT]   (binary: MANUK_MCP_BIN or target/release/manuk-mcp; exit 1 if the share excluding the tool list is below --min)"""
import argparse, json, os, random, re, statistics, subprocess, sys, tempfile, threading, time, urllib.request, urllib.error

HERE = os.path.dirname(os.path.abspath(__file__)); ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, HERE); sys.path.insert(0, os.path.join(ROOT, "scripts"))
import harness, fixtures, layer2

PAGE = re.compile(r"^page: (\S+)$", re.M)


def lcp(a, b):
    n = 0; m = min(len(a), len(b))
    while n < m and a[n] == b[n]: n += 1
    return n


def agent_requests(base, traj):
    """-> list of serialized requests (one per turn) from one fresh process."""
    cli = harness.Stdio(harness.Arm("engine-proc-full", 1)._cmd(), {}); cli.hello(); reqs = []
    try:
        tl = cli.call("tools/list", {}).get("result", {}).get("tools", [])
        tools = [{"type": "function", "function": {"name": t["name"], "description": (t.get("description") or "")[:600], "parameters": t.get("inputSchema") or {"type": "object"}}} for t in tl]
        msgs = [{"role": "user", "content": layer2.PREFIX + traj["prompt"].replace("{BASE}", base)}]; page = None; n = 0
        for st in traj["traj"]:
            reqs.append(json.dumps(tools) + json.dumps(msgs))
            tcs = []; results = []
            for name, args in st["calls"]:
                args = json.loads(json.dumps(args).replace("{BASE}", base)); args.pop("page", None)
                if name != "navigate" and page: args["page"] = page
                n += 1; tcs.append({"id": f"c{n}", "type": "function", "function": {"name": name, "arguments": json.dumps(args)}})
                out, _ = cli.tool(name, args); results.append((f"c{n}", out)); m = PAGE.findall(out); page = m[-1] if m else page
            msgs.append({"role": "assistant", "content": None, "tool_calls": tcs})
            for cid, out in results: msgs.append({"role": "tool", "tool_call_id": cid, "content": out[:12000]})
    finally: cli.close()
    return reqs, len(json.dumps(tools))


def main():
    ap = argparse.ArgumentParser(); ap.add_argument("--min", type=float, default=0.0); ap.add_argument("--traj", default=os.path.join(ROOT, "docs/sprint/fl/a6/a6-traj.jsonl")); a = ap.parse_args()
    srv = fixtures.serve(); threading.Thread(target=srv.serve_forever, daemon=True).start(); base = f"http://127.0.0.1:{srv.server_address[1]}"
    rows = [json.loads(l) for l in open(a.traj)]; shares = []; tot_b = tot_hit = conv_b = conv_hit = 0
    for task in layer2.TASKS:
        cand = sorted([r for r in rows if r["arm"] == "engine-proc-full" and r["task"] == task], key=lambda r: r["wall_s"])
        if not cand: sys.exit(f"no recorded engine trajectory for {task}")
        t = dict(cand[len(cand) // 2]); t["prompt"] = layer2.TASKS[task][0]
        (A, tl), (B, _) = agent_requests(base, t), agent_requests(base, t)
        hit = sum(max(lcp(x, b) for x in A) for b in B); tb = sum(len(b) for b in B); tot_b += tb; tot_hit += hit; conv_b += tb - tl * len(B); conv_hit += hit - tl * len(B)
        print(f"{task}: {len(B)} turns, B bytes served from A's cache {hit}/{tb} = {hit / tb * 100:.1f}%  (turn1 {max(lcp(x, B[0]) for x in A) / len(B[0]) * 100:.1f}%)")
        shares.append(hit / tb * 100)
    share = tot_hit / tot_b * 100
    print(f"cross-agent prefix share excluding the (always shared) tool list: {conv_hit / conv_b * 100:.1f}%")
    print(f"cross-agent prefix share (all tasks, by bytes): {share:.1f}%  bin={harness.mcp_bin()}  chrome_ver={harness.pin()}")
    sys.exit(0 if conv_hit / conv_b * 100 >= a.min else 1)


if __name__ == "__main__": main()
