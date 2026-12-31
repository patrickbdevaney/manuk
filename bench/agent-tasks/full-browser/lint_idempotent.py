#!/usr/bin/env python3 -I
"""FL.A5.f pre-flight lint: is each flow idempotent on a shared profile?

  python3 -I bench/agent-tasks/full-browser/lint_idempotent.py [--flows-file PATH] [--mutate FID]
                                                               [--out FILE.tsv] [--summary FILE.json]

Every model-free flow (the 54 without a `restart` step, as soak.py selects them) runs TWICE back-to-back on ONE
manuk-mcp process and ONE profile: run A, then run B, both with the flow's own verify condition. A flow whose verdict
(pass bit) differs between A and B is flagged as non-idempotent: a second run of the same flow would not get the same
answer, so a long-lived agent session on that profile cannot replay it. Nothing else is measured; no RSS, no timing.

--flows-file PATH : lint this flows.py instead of the one beside this script (e.g. a pre-fix copy from git history).
                    The file is loaded as the `flows` module; it must register flows with the same helpers.
--mutate FID      : red control. FID's second-run verdict is inverted (a verdict that depends on run count, not on the page),
                    so FID must be flagged every time. Deterministic on purpose: a random draw can pass by chance. Exits 1 when flagged.

Exit status: 0 when no flow is flagged, 1 when at least one is (the gate output is the `flagged` list in the summary).
Every row carries chrome_ver. Touches .git/sprint-working once per flow.
"""
import argparse, hashlib, importlib.util, json, os, pathlib, sys, tempfile, time

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[2]
ap = argparse.ArgumentParser()
ap.add_argument("--flows-file", default="")
ap.add_argument("--mutate", default="")
ap.add_argument("--out", default="")
ap.add_argument("--summary", default="")
ap.add_argument("--call-timeout", type=float, default=60.0)
A = ap.parse_args()

sys.path[:0] = [str(HERE), str(ROOT / "python")]
if A.flows_file:
    spec = importlib.util.spec_from_file_location("flows", A.flows_file)
    mod = importlib.util.module_from_spec(spec); sys.modules["flows"] = mod; spec.loader.exec_module(mod)

import server, flows, verify                      # noqa: E402
import run as R                                   # noqa: E402
import soak                                       # noqa: E402  (guarded(), Hang, touch())

PIN = R.PIN


def main():
    soak_flows = [f for f in flows.FLOWS if not any(s[0] == "restart" for s in f["steps"])]
    port, _ = server.start()
    tmp = pathlib.Path(tempfile.mkdtemp(prefix="a5f-lint-"))
    prof, dl = tmp / "profile", tmp / "dl"; prof.mkdir(); dl.mkdir()
    R.UPDIR.mkdir(parents=True, exist_ok=True)
    for n, b in verify.FILES.items(): (R.UPDIR / n).write_bytes(b)

    def new_arm():
        return R.ManukArm(f"http://127.0.0.1:{port}/f/x/", prof, dl, None)

    arm = new_arm()
    runs = []   # (flow id, run letter, pass bit, status, why)
    for fl in soak_flows:
        fid = fl["id"]
        verdicts = {}
        for letter in ("A", "B"):             # back-to-back, same process, same profile
            soak.touch()
            status, err, T = "ok", "", {}
            if arm.m.p.poll() is not None:    # the process died between runs: count it, start a fresh one on the profile
                status, err = "crash", "process exited between runs"; arm = new_arm()
            before = set(os.listdir(dl))
            server.reset(fid)
            arm.base = f"http://127.0.0.1:{port}/f/{fid}/"; arm.dialog = None
            try:
                for st in fl["steps"]:
                    soak.guarded(lambda st=st: arm.run_step(st, T), A.call_timeout)
            except soak.Hang as e:
                status, err = "hang", str(e)
            except Exception as e:
                status, err = "error", str(e)[:160]
            if status in ("hang", "error"):
                try: arm.m.p.kill()
                except Exception: pass
                arm = new_arm()
            new = sorted(f for f in set(os.listdir(dl)) - before if (dl / f).is_file())
            X = {"dl": {f: hashlib.sha256((dl / f).read_bytes()).hexdigest() for f in new}}
            time.sleep(0.5)                  # let page beacons land, as soak.py does
            ok, why = verify.check(fl["verify"], fid, server.events(fid), T, X)
            ok = bool(ok) and status == "ok" and not err
            if A.mutate and fid == A.mutate and letter == "B": ok = not ok
            for f in new:
                try: (dl / f).unlink()
                except OSError: pass
            verdicts[letter] = int(ok)
            runs.append({"flow": fid, "run": letter, "pass": int(ok), "status": status, "why": (err + " | " if err else "") + str(why)[:200]})
        if verdicts["A"] != verdicts["B"]:
            print(f"NON-IDEMPOTENT {fid}: run A pass={verdicts['A']} run B pass={verdicts['B']}", flush=True)
    try: arm.stop()
    except Exception: pass

    flagged = sorted({r["flow"] for r in runs if len({x["pass"] for x in runs if x["flow"] == r["flow"]}) > 1})
    summary = {"chrome_ver": PIN, "flows_linted": len(soak_flows), "runs": len(runs),
               "flows_file": A.flows_file or "flows.py (beside lint_idempotent.py)", "mutate": A.mutate or None,
               "flagged": flagged, "flagged_count": len(flagged), "gate_clean": not flagged}
    if A.out:
        with open(A.out, "w") as f:
            f.write("\t".join(["flow", "run", "pass", "status", "why", "chrome_ver"]) + "\n")
            for r in runs: f.write("\t".join([r["flow"], r["run"], str(r["pass"]), r["status"], r["why"], PIN]) + "\n")
    if A.summary: pathlib.Path(A.summary).write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps(summary, indent=2))
    sys.exit(1 if flagged else 0)


if __name__ == "__main__":
    main()
