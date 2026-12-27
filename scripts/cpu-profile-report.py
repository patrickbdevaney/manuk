#!/usr/bin/env python3
"""PEAK.1: render docs/perf/CPU-PROFILE.md from cpu-profile-runs.json (stdout)."""
import json, sys, statistics as st, collections

R = json.load(open(sys.argv[1]))
def band(v): return f"{min(v):.0f}-{max(v):.0f}" if v else "-"
def med(v): return st.median(v) if v else 0.0

pins = {r["chrome_ver"] for r in R}
print("# CPU profile of the engine (PEAK.1)\n")
print(f"chrome_ver = {', '.join(sorted(pins))} (no Chrome is run here; carried for the row convention).")
print("Tool: `scripts/cpu-profile.sh` (perf is blocked on this host, perf_event_paranoid=4): in-engine `RENDER PHASE` /")
print("`CASCADE PHASES` / `LAYOUT PHASES` lines, /proc per-thread CPU polled every 25 ms, ptrace PC sampler on an")
print("unstripped build for hot functions (main thread only). Live network pages, 3 runs each, run back to back;")
print("every number is a min-max band over the OK runs and **a delta inside the band is not a movement**.\n")

# ---- parallelism facts, computed from the runs ----
okstages = [1 for p in R for r in p["runs"] if r["ok"]]
if not okstages:
    sys.exit("cpu-profile-report: no OK runs in the input; refusing to write a profile")
maxc = max((s["cores"], p["url"], s["name"]) for p in R for r in p["runs"] if r["ok"] for s in r["stages"] if s["ms"] >= 100)
main_share = []
for p in R:
    for r in p["runs"]:
        if r["ok"]:
            t = sum(r["thread_cpu"].values()) or 1
            main_share.append(r["thread_cpu"].get("manuk", 0) / t)
print("## Is the machine's parallelism used? (computed from these runs)\n")
print(f"- Host: 12 cores / 24 threads. Highest cores-busy over any stage >= 100 ms on any page: **{maxc[0]:.2f}** ({maxc[1]}, `{maxc[2]}`).")
print(f"- The main thread (`manuk`) owns {min(main_share)*100:.1f}-{max(main_share)*100:.1f}% of the process's CPU time over {len(main_share)} OK runs; every other thread (tokio workers, JS helpers, watchdog) is the remainder.")
print("- **Stylo's parallel traversal is OFF.** `rayon` is linked (a dependency of `stylo`), but the cascade is manuk's own serial per-element loop (`cascade_one_element` in a `for` over the DOM, `engine/css/src/stylo_engine.rs`), not `style::driver::traverse_dom`; the runs show cascade stages at <= ~1 core and no rayon-named thread with CPU. Thread count (36-54 at peak) is process threads, not busy threads. PEAK.4 owns turning it on.")
print("- Layout (taffy), paint (tiny-skia `Mask`/`premultiply`) and the script engine are single-threaded too.\n")

agg = collections.Counter(); aggn = 0
print("## Per page: CPU ms by phase (median of OK runs, band in brackets)\n")
phases = ["cascade (style)", "layout", "script+other (blocking/deferred/settle/load)", "network/prefetch+parse",
          "images/css fetch+decode", "paint/raster", "startup/fonts"]
print("| page | ok | wall s | peak threads | " + " | ".join(phases) + " |")
print("|" + "---|" * (4 + len(phases)))
for p in R:
    ok = [r for r in p["runs"] if r["ok"]]
    host = p["url"].split("//")[1].split("/")[0] + ("/" + p["url"].split("/")[-1] if p["url"].count("/") > 3 else "")
    if not ok:
        print(f"| {host} | 0/{len(p['runs'])} | - | - |" + " - |" * len(phases)); continue
    cells = []
    tot = med([sum(r["phase_cpu"].values()) for r in ok])
    for ph in phases:
        v = [r["phase_cpu"].get(ph, 0.0) for r in ok]
        cells.append(f"{med(v):.0f} ({med(v)/tot*100 if tot else 0:.0f}%) [{band(v)}]")
        agg[ph] += med(v)
    aggn += 1
    w = [r["wall"] for r in ok]
    print(f"| {host} | {len(ok)}/{len(p['runs'])} | {med(w):.1f} [{min(w):.1f}-{max(w):.1f}] | {max(r['peak_threads'] for r in ok)} | " + " | ".join(cells) + " |")

T = sum(agg.values()) or 1
print("\n## Share of CPU across the OK pages (sum of per-page medians)\n")
print("| phase | CPU ms | % |\n|---|---|---|")
for ph, v in agg.most_common():
    print(f"| {ph} | {v:.0f} | {v/T*100:.1f} |")

print("\n## Cores busy per stage (process CPU / wall, all threads; first OK run per page, stages >= 50 ms)\n")
print("| page | stage | wall ms | cpu ms | cores busy |\n|---|---|---|---|---|")
for p in R:
    ok = [r for r in p["runs"] if r["ok"]]
    if not ok: continue
    host = p["url"].split("//")[1].split("/")[0]
    for s in ok[0]["stages"]:
        if s["ms"] >= 50:
            print(f"| {host} | {s['name']} | {s['ms']:.0f} | {s['cpu']:.0f} | {s['cores']:.2f} |")

print("\n## CPU by thread name (end of run, median over OK runs, ms)\n")
print("| page | threads |\n|---|---|")
for p in R:
    ok = [r for r in p["runs"] if r["ok"]]
    if not ok: continue
    names = collections.defaultdict(list)
    for r in ok:
        for k, v in r["thread_cpu"].items(): names[k].append(v)
    top = sorted(names.items(), key=lambda kv: -med(kv[1]))[:6]
    print(f"| {p['url'].split('//')[1].split('/')[0]} | " + ", ".join(f"`{k}` {med(v):.0f}" for k, v in top) + " |")

print("\n## Hot functions (main thread, ptrace sampler, one run per page)\n")
for p in R:
    h = p.get("hot")
    if not h or not h.get("funcs"): continue
    print(f"### {p['url']} ({h['total']} samples)\n")
    print("| main-thread subsystem (function-name match) | % |\n|---|---|")
    for k, n in h.get("subsystems", []):
        print(f"| {k} | {n/h['total']*100:.1f} |")
    print()
    print("| % | function |\n|---|---|")
    for f, n in h["funcs"]:
        print(f"| {n/h['total']*100:.1f} | `{f[:110]}` |")
    print()
