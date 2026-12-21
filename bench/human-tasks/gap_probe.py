#!/usr/bin/env python3
"""FL.H2.a gap probe: for each task id, run ONE pass of the H2 task in one arm and save a screenshot pair
(before the first action / after the first action) plus the evidence the census classifies on:
pixel diff after the first click, window-title before/after, locator output, task detail.
    python3 bench/human-tasks/gap_probe.py --arm manuk|chrome --ids t006,t007 --out docs/sprint/fl/h2a
Reuses run.py unchanged (same locator, same rules)."""
import argparse, json, pathlib, sys, time
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import run

def probe(arm, task, outdir):
    rec = dict(task=task["id"], kind=task["kind"], url=task["url"], shots=[])
    t0 = time.time()
    locs = arm.locate(task["url"]) if task["kind"] != "read_scroll" else {}
    rec["loc"] = {k: bool(v) for k, v in (locs or {}).items() if k != "links"}
    rec["nlinks"] = len((locs or {}).get("links") or [])
    arm.goto(task["url"])
    first = arm.shot(); first.save(outdir / f"{task['id']}.{arm_name}.before.png")
    rec["title_before"] = getattr(arm, "title", lambda: "")()
    orig_click = arm.click
    state = {"n": 0}
    def click(x, y):
        s = arm.shot(); orig_click(x, y); e = arm.shot(); state["n"] += 1
        if state["n"] == 1:
            e.save(outdir / f"{task['id']}.{arm_name}.after.png")
            rec["diff_after_first_click"] = round(run.pdiff(s, e), 4)
            rec["title_after_first_click"] = getattr(arm, "title", lambda: "")()
            rec["click_xy"] = [x, y]
    arm.click = click
    ok, det = run.KINDS[task["kind"]](arm, locs, task["url"])
    arm.click = orig_click
    if state["n"] == 0:   # keyboard-only kinds (read_scroll): the pair is first frame / after 3 PageDowns
        arm.shot().save(outdir / f"{task['id']}.{arm_name}.after.png")
    rec.update(ok=ok, detail=det, secs=round(time.time() - t0))
    return rec

ap = argparse.ArgumentParser()
ap.add_argument("--arm", default="manuk"); ap.add_argument("--ids", required=True); ap.add_argument("--out", required=True)
a = ap.parse_args(); arm_name = a.arm
out = pathlib.Path(a.out); out.mkdir(parents=True, exist_ok=True)
tasks = {t["id"]: t for t in run.read_tasks(run.HERE / "tasks.tsv")}
arm = run.ManukArm(":111") if a.arm == "manuk" else run.ChromeArm(9460)
try:
    for i in a.ids.split(","):
        try: r = probe(arm, tasks[i], out)
        except Exception as e: r = dict(task=i, error=f"{type(e).__name__}:{e}")
        finally:
            if a.arm == "manuk": arm.close_win()
        run.touch(); print(json.dumps(r), flush=True)
        with open(out / f"probe.{a.arm}.jsonl", "a") as f: f.write(json.dumps(r) + "\n")
finally: arm.close()
