#!/usr/bin/env python3
"""W7.T1.a: V8 arm re-run on a PINNED d8 (V8 14.5.201, prebuilt from storage.googleapis.com/chromium-v8,
md5-verified at download). Writes TSV rows with engine='v8-d8-<version>' so they never mix with the
node-20.16 rows (engine='v8'). The version is read from d8 itself (version() in v8-d8.js); the run aborts
if it differs from --version-expect.
usage: python3 -I run-d8.py [--runs 3] [--d8 PATH] [--version-expect 14.5.201]
"""
import sys, os, re, json, subprocess, argparse, time

HERE = os.path.dirname(os.path.abspath(__file__))
ap = argparse.ArgumentParser()
ap.add_argument("--runs", type=int, default=3)
ap.add_argument("--d8", default=os.path.expanduser("~/.cache/manuk-d8/14.5.201/d8"))
ap.add_argument("--version-expect", default="14.5.201")
a = ap.parse_args()

pin = os.environ.get("MANUK_CHROME_PIN", "")
if not pin:
    sys.exit("MANUK_CHROME_PIN must be set (repo-wide diff rule)")


def rss_wall(args):
    t0 = time.time()
    p = subprocess.Popen(["/usr/bin/time", "-f", "%M", a.d8] + args,
                         stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    out, err = p.communicate()
    wall = (time.time() - t0) * 1000
    return out, wall, int(err.split()[-1]) / 1024


def result(out, what):
    x = re.search(r"RESULT (\{.*\})", out)
    assert x, f"d8 {what} produced no RESULT: {out[:300]}"
    return json.loads(x.group(1))


DRV = os.path.join(HERE, "v8-d8.js")
ver = result(rss_wall([DRV, "--", "version"])[0], "version")["v8"]
if not ver.startswith(a.version_expect):
    sys.exit(f"d8 version {ver!r} != expected {a.version_expect!r}")
ENGINE = f"v8-d8-{ver}"


def kernel():
    out, wall, rss = rss_wall([DRV, "--", "kernel", os.path.join(HERE, "kernel.js")])
    return result(out, "kernel"), wall, rss


def realms():
    out, wall, rss = rss_wall([DRV, "--", "realms"])
    return result(out, "realms"), wall, rss


def empty():
    _, wall, rss = rss_wall([DRV, "--", "empty"])
    return wall, rss


print("engine\tmetric\trun\tvalue\tunit\tchrome_ver")


def row(e, mtr, r, v, u):
    print(f"{e}\t{mtr}\t{r}\t{v:.2f}\t{u}\t{pin}", flush=True)


for r in range(1, a.runs + 1):
    k, w, rs = kernel()
    row(ENGINE, "kernel_process_wall", r, w, "ms")
    row(ENGINE, "kernel_process_rss", r, rs, "MB")
    for kk, v in k.items():
        row(ENGINE, "kernel_" + kk, r, v, "ms")
    k, w, rs = realms()
    row(ENGINE, "50_vm_contexts", r, k["iframe_realms_ms"], "ms")
    row(ENGINE, "50_vm_contexts_rss", r, rs, "MB")
    w, rs = empty()
    row(ENGINE, "empty_process_wall", r, w, "ms")
    row(ENGINE, "empty_process_rss", r, rs, "MB")
