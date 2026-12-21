#!/usr/bin/env python3
"""FL.H2.a hit census: for each task, run locator.js in manuk's render path and report, per located control, whether
document.elementFromPoint at the click point is the control (or inside it). A control whose own centre is covered by another
element is a click that cannot land on it in any engine that paints what it lays out.
    python3 bench/human-tasks/gap_hit.py --arm manuk|chrome --ids t006,t035 > out.jsonl"""
import argparse, json, pathlib, subprocess, sys
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import run
WRAP = r"""(function(){var L=JSON.parse(%s);
var out={};['search','form','menu','video'].forEach(function(k){var b=L[k];if(!b)return;var e=document.elementFromPoint(b.x,b.y);out[k]={x:b.x,y:b.y,top:e?(e.tagName+'.'+(e.className&&e.className.baseVal===undefined?String(e.className).slice(0,40):'')):null};});
out.links=(L.links||[]).map(function(b){var e=document.elementFromPoint(b.x,b.y);var a=e&&e.closest?e.closest('a[href]'):null;return {x:b.x,y:b.y,href:b.href.slice(0,60),on_anchor:!!a&&a.href===b.href,top:e?e.tagName+'.'+String(e.className&&e.className.baseVal===undefined?e.className:'').slice(0,40):null};});
return JSON.stringify(out);})()"""
ap = argparse.ArgumentParser(); ap.add_argument("--ids", required=True); a = ap.parse_args()
tasks = {t["id"]: t for t in run.read_tasks(run.HERE / "tasks.tsv")}
arm = run.ManukArm(":112")
try:
    for i in a.ids.split(","):
        t = tasks[i]; run.touch()
        js = "console.warn('HTLOC'+(function(){var RAW=" + run.LOCATOR + ";return " + (WRAP % "RAW") + ";})())"
        try:
            o = subprocess.run([str(run.BIN), "--allow-private-network", "render", t["url"], "--gui-path", "--width", "1024", "--height", "692", "-o", "/dev/null"],
                               capture_output=True, text=True, timeout=120, env=dict(arm.env(), MANUK_RENDER_EVAL=js)).stderr
            r = [json.loads(l.split("HTLOC", 1)[1]) for l in o.splitlines() if "HTLOC" in l]
            print(json.dumps(dict(task=i, kind=t["kind"], hit=r[0] if r else None)), flush=True)
        except Exception as e: print(json.dumps(dict(task=i, error=str(e))), flush=True)
finally: arm.close()
