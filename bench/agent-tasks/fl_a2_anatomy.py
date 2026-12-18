#!/usr/bin/env python3 -I
"""FL.A2: per-component token anatomy of Claude-Code stream-json transcripts (own-suite tr-<arm>/ dirs).
usage: fl_a2_anatomy.py DIR [DIR...]   (each DIR = one arm's transcripts, *.jsonl)
Components per task (mean over transcripts), in tokens:
  billed      = result.usage input+output+cache_create (the SCOREBOARD 'tokens/task' metric)
  output      = result.usage.output_tokens; of which thinking = output_tokens_details.thinking_tokens
  obs_est     = chars of tool_result text / 3.5   (observation; page text returned by the browser tools)
  act_est     = chars of tool_use input JSON / 3.5 (action arguments)
  answer_est  = chars of final text / 3.5
  fixed       = billed - output - obs_est - act_est   (system prompt + builtin/MCP tool schemas, estimated by subtraction)
  turns, ctx_peak = max(input+cache_read+cache_create) over assistant messages
chars/3.5 is an estimate (no tokenizer offline); obs/act are therefore labelled _est. billed/output are exact."""
import sys, json, glob, os, statistics as st
CPT = 3.5
def tr(path):
    obs = act = ans = 0; turns = 0; res = None; peak = 0
    for l in open(path):
        try: d = json.loads(l)
        except Exception: continue
        t = d.get("type")
        if t == "assistant":
            m = d["message"]; u = m.get("usage") or {}
            peak = max(peak, (u.get("input_tokens") or 0) + (u.get("cache_read_input_tokens") or 0) + (u.get("cache_creation_input_tokens") or 0))
            for c in m["content"]:
                if c["type"] == "tool_use": act += len(json.dumps(c["input"])); turns += 1
                elif c["type"] == "text": ans += len(c["text"])
        elif t == "user":
            cs = d["message"]["content"]
            if isinstance(cs, list):
                for c in cs:
                    if c.get("type") == "tool_result":
                        x = c["content"]
                        obs += sum(len(i.get("text", "")) for i in x) if isinstance(x, list) else len(str(x))
        elif t == "result": res = d
    if not res: return None
    u = res["usage"]; out = u["output_tokens"]; th = (u.get("output_tokens_details") or {}).get("thinking_tokens", 0)
    billed = u["input_tokens"] + out + u["cache_creation_input_tokens"]
    return dict(billed=billed, total=billed + u["cache_read_input_tokens"], output=out, thinking=th, obs=obs / CPT, act=act / CPT, ans=ans / CPT, turns=turns, peak=peak)
def main(dirs):
    print("| arm | n | billed/task | output | (thinking) | obs_est | act_est | fixed(subtr) | turns | obs share of billed | total incl cache_read |")
    print("|---|---|---|---|---|---|---|---|---|---|---|")
    for d in dirs:
        rows = [r for r in (tr(p) for p in sorted(glob.glob(d + "/*.jsonl"))) if r]
        if not rows: continue
        m = lambda k: st.mean(r[k] for r in rows)
        fixed = m("billed") - m("output") - m("obs") - m("act")
        print(f"| {os.path.basename(d.rstrip('/'))} | {len(rows)} | {m('billed'):,.0f} | {m('output'):,.0f} | {m('thinking'):,.0f} | {m('obs'):,.0f} | {m('act'):,.0f} | {fixed:,.0f} | {m('turns'):.1f} | {m('obs')/m('billed'):.0%} | {m('total'):,.0f} |")
main(sys.argv[1:])
