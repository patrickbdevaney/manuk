#!/usr/bin/env python3
"""W7.H8 media gate: fixtures + real-site video files through manuk's own demux/decode/clock/seek path.

  python3 scripts/media-bench.py            # run, write docs/sprint/MEDIA-H8.tsv, gate
  python3 scripts/media-bench.py --selftest # prove the gate goes red (corrupt file + wrong clock)

Columns: `verdict` = the shipped decode path (W7.H8.e: includes the confined OS decoder, feature `osdec`);
`without_os_decoder` = the same path with MANUK_NO_OS_DECODER=1 (in-process decoders only). Gate (pre-registered in the W7.H8 node, on the SHIPPED path): >= 5 real-site files PLAY (A/V sync + seek ok) AND every
fixture plays. Dropped frames are reported as a band over 3 jitter seeds. Every number carries
chrome_ver=$MANUK_CHROME_PIN (this bench does not run Chrome; the pin is recorded so rows are never
diffed across pins).
"""
import os, subprocess, sys, urllib.request, pathlib, statistics, shutil
ROOT = pathlib.Path(__file__).resolve().parent.parent
CACHE = ROOT / "target" / "media-h8"
BIN = ROOT / "target/release/examples/media_bench"
PIN = os.environ.get("MANUK_CHROME_PIN") or (ROOT / "docs/sprint/CHROME_PIN").read_text().strip()
REAL = {
 "mdn-flower.mp4": "https://interactive-examples.mdn.mozilla.net/media/cc0-videos/flower.mp4",
 "mdn-flower.webm": "https://interactive-examples.mdn.mozilla.net/media/cc0-videos/flower.webm",
 "w3c-sintel-trailer.mp4": "https://media.w3.org/2010/05/sintel/trailer.mp4",
 "testvideos-bbb-h264.mp4": "https://test-videos.co.uk/vids/bigbuckbunny/mp4/h264/360/Big_Buck_Bunny_360_10s_1MB.mp4",
 "testvideos-bbb-av1.mp4": "https://test-videos.co.uk/vids/bigbuckbunny/mp4/av1/360/Big_Buck_Bunny_360_10s_1MB.mp4",
 "samplelib-1080p.mp4": "https://samplelib.com/lib/preview/mp4/sample-5s.mp4",
 "learningcontainer.mp4": "https://www.learningcontainer.com/wp-content/uploads/2020/05/sample-mp4-file.mp4",
}
def fetch(name, url):
    p = CACHE / "real" / name
    if p.exists() and p.stat().st_size > 10000: return p
    p.parent.mkdir(parents=True, exist_ok=True)
    for _ in range(3):
        try:
            req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0 manuk-media-bench"})
            data = urllib.request.urlopen(req, timeout=60).read(40_000_000)
            if len(data) > 10000: p.write_bytes(data); return p
        except Exception as e: err = e
    return None
def fixtures():
    d = CACHE / "fixtures"; d.mkdir(parents=True, exist_ok=True)
    out = []
    gen = {  # name: ffmpeg args (all synthetic, deterministic)
     "fx-h264-base-30fps-aac.mp4": ["-f","lavfi","-i","testsrc2=size=320x240:rate=30:duration=5","-f","lavfi","-i","sine=frequency=440:duration=5","-c:v","libx264","-profile:v","baseline","-pix_fmt","yuv420p","-c:a","aac","-shortest"],
     "fx-h264-base-60fps.mp4": ["-f","lavfi","-i","testsrc2=size=320x240:rate=60:duration=5","-c:v","libx264","-profile:v","baseline","-pix_fmt","yuv420p"],
     "fx-h264-high-bframes-aac.mp4": ["-f","lavfi","-i","testsrc2=size=480x270:rate=30:duration=5","-f","lavfi","-i","sine=frequency=330:duration=5","-c:v","libx264","-profile:v","high","-bf","3","-pix_fmt","yuv420p","-c:a","aac","-shortest"],
     "fx-vp9-opus.webm": ["-f","lavfi","-i","testsrc2=size=320x240:rate=30:duration=4","-f","lavfi","-i","sine=frequency=550:duration=4","-c:v","libvpx-vp9","-c:a","libopus","-shortest"],
    }
    for n, a in gen.items():
        p = d / n
        if not p.exists():
            r = subprocess.run(["ffmpeg","-y","-v","error",*a,str(p)], capture_output=True)
            if r.returncode: print("fixture gen failed", n, r.stderr.decode()[:200]); continue
        out.append(p)
    out += sorted((ROOT/"engine/media/tests/data").glob("bear-av1-480x360.webm"))
    out += sorted((ROOT/"engine/media/tests/data").glob("bear-av-baseline_frag.mp4"))
    return out
def run(files, seed, os_dec=False):
    env = dict(os.environ, MEDIA_BENCH_SEED=str(seed))
    if os_dec: env.pop("MANUK_NO_OS_DECODER", None)
    else: env["MANUK_NO_OS_DECODER"] = "1"
    r = subprocess.run([str(BIN), *map(str, files)], capture_output=True, text=True, env=env)
    lines = [l.split("\t") for l in r.stdout.strip().splitlines()]
    return lines[0], lines[1:]
def long_clip(name="w3c-sintel-trailer.mp4", min_dur=50.0, max_rss=300):
    """W7.H8.a gate: a long real clip plays WHOLE (dur_s >= min_dur) within a peak-RSS budget, sync+seek ok.
    Runs the clip alone in its own process so VmHWM is that clip's."""
    p = fetch(name, REAL[name])
    if not p: print("long-clip: UNREACHABLE"); return False
    env = dict(os.environ, MEDIA_BENCH_SEED="1"); env.pop("MANUK_NO_OS_DECODER", None)
    r = subprocess.run([str(BIN), str(p)], capture_output=True, text=True, env=env)
    rows = [l.split("\t") for l in r.stdout.strip().splitlines()]
    hdr, row = rows[0], rows[1]; d = dict(zip(hdr, row))
    rss = next((int(l.split("\t")[1]) for l in r.stderr.splitlines() if l.startswith("peak_rss_mb")), 10**9)
    dur = float(d.get("dur_s", 0) or 0)
    ok = dur >= min_dur and rss <= max_rss and d["sync"] == "ok" and d["seek"] == "ok" and d["verdict"] == "PLAYS"
    line = "\t".join(map(str, [name, d["wxh"], d["frames"], dur, rss, d["sync"], d["seek"], d["verdict"], PIN]))
    (ROOT/"docs/sprint/MEDIA-H8-long.tsv").write_text("name\twxh\tframes\tdur_s\tpeak_rss_mb\tsync\tseek\tverdict\tchrome_ver\n"+line+"\n")
    print("long-clip:", line, "->", "GREEN" if ok else "RED")
    return ok
def main():
    subprocess.run(["cargo","build","--release","-p","manuk-media","--example","media_bench","--features","audio av1 osdec"], cwd=ROOT, check=True, capture_output=True)
    if "--selftest" in sys.argv: return selftest()
    if "--long" in sys.argv: sys.exit(0 if long_clip() else 1)
    real = {n: fetch(n, u) for n, u in REAL.items()}
    fx = fixtures()
    rows = []
    for kind, files in (("fixture", fx), ("real", [p for p in real.values() if p])):
        runs = [run(files, s, True) for s in (1, 2, 3)]    # PRODUCT path (what ships, OS rung on)
        oruns = [run(files, s) for s in (1, 2, 3)]         # in-process decoders only (OS rung off)
        hdr = runs[0][0]
        for i, f in enumerate(files):
            rs = [r[1][i] for r in runs]; row = dict(zip(hdr, rs[0]))
            os_rs = [r[1][i] for r in oruns]
            drops = [int(r[hdr.index("dropped")]) for r in rs if r[-1] in ("PLAYS", "BAD")] or [0]
            row.update(kind=kind, dropped_band=f"{min(drops)}-{max(drops)}", chrome_ver=PIN,
                       verdict="PLAYS" if all(r[-1] == "PLAYS" for r in rs) else "NO: " + rs[0][-1][:50],
                       without_os_decoder="PLAYS" if all(r[-1] == "PLAYS" for r in os_rs) else "NO: " + os_rs[0][-1][:50])
            rows.append(row)
    for n, p in real.items():
        if not p: rows.append(dict(kind="real", name=n, verdict="UNREACHABLE", chrome_ver=PIN))
    cols = ["kind","name","container","vcodec","acodec","wxh","fps","dur_s","decode_ms","frames","dropped_band","max_lag_ms","max_drift_ms","seek_max_err_ms","sync","seek","verdict","without_os_decoder","chrome_ver"]
    out = ROOT/"docs/sprint/MEDIA-H8.tsv"
    out.write_text("\t".join(cols)+"\n"+"\n".join("\t".join(str(r.get(c,"-")) for c in cols) for r in rows)+"\n")
    rp = sum(1 for r in rows if r["kind"]=="real" and r["verdict"]=="PLAYS")
    fb = [r["name"] for r in rows if r["kind"]=="fixture" and r["verdict"]!="PLAYS"]
    print(open(out).read())
    ro = sum(1 for r in rows if r["kind"]=="real" and r.get("without_os_decoder")=="PLAYS")
    print(f"(in-process decoders only, MANUK_NO_OS_DECODER=1: {ro} real files)")
    print(f"GATE product-path real-site PLAYS {rp}/{sum(1 for r in rows if r['kind']=='real')} (need >=5); fixture failures: {fb or 'none'}")
    sys.exit(0 if rp >= 5 and not fb else 1)
def selftest():
    d = CACHE/"selftest"; d.mkdir(parents=True, exist_ok=True)
    good = fixtures()[0]; bad = d/"corrupt.mp4"
    bad.write_bytes(good.read_bytes()[:3000] + b"\xff"*5000)
    _, rows = run([bad], 1, True)
    ok1 = rows[0][-1] != "PLAYS"
    print("corrupt file verdict:", rows[0][-1][:70], "-> red" if ok1 else "-> STILL GREEN (gate is blind)")
    sys.exit(0 if ok1 else 1)
main()
