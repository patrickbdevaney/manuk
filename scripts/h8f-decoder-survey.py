#!/usr/bin/env python3
"""W7.H8.f: pure-Rust H.264/VP8/VP9 decoder crates vs the media-bench real files.
Builds tools/h8f-bench (own workspace), demuxes each real file's video to an elementary stream with ffmpeg
(bench-only, never shipped), decodes it with each candidate, compares EVERY frame bit-exact to ffmpeg's I420,
prints/writes docs/sprint/MEDIA-H8F.tsv. `--selftest`: a corrupted stream and a wrong reference must score exact=0."""
import json, os, pathlib, subprocess, sys, time
ROOT = pathlib.Path(__file__).resolve().parent.parent
REAL = ROOT/"target/media-h8/real"; FX = ROOT/"target/media-h8/fixtures"
W = ROOT/"target/h8f"; W.mkdir(parents=True, exist_ok=True)
PIN = os.environ.get("MANUK_CHROME_PIN", "145.0.7632.116")
H264 = ["rusty_h264-decoder", "rust_h264", "sillstone-h264"]
VP8 = ["vp8-decoder", "fabric_vp8"]
VP9 = ["rusty_vp9", "vp9dec", "fabric_vp9"]
FILES = [  # (kind, path, codec)  real set = the 7 of media-bench; AV1 not in scope. VP9: no real file, fixture only.
    ("real", REAL/"mdn-flower.mp4", "h264"), ("real", REAL/"w3c-sintel-trailer.mp4", "h264"),
    ("real", REAL/"testvideos-bbb-h264.mp4", "h264"), ("real", REAL/"samplelib-1080p.mp4", "h264"),
    ("real", REAL/"learningcontainer.mp4", "h264"), ("real", REAL/"mdn-flower.webm", "vp8"),
    ("fixture", FX/"fx-h264-high-bframes-aac.mp4", "h264"), ("fixture", FX/"fx-vp9-opus.webm", "vp9"),
]
BIN = ROOT/"tools/h8f-bench/target/release/h8f-bench"
def sh(*a, **k): return subprocess.run(a, capture_output=True, text=True, **k)
def prep(p, codec):
    es = W/(p.name + (".h264" if codec == "h264" else ".ivf"))
    fmt = ["-bsf:v", "h264_mp4toannexb", "-f", "h264"] if codec == "h264" else ["-f", "ivf"]
    if not es.exists(): sh("ffmpeg", "-y", "-v", "error", "-i", str(p), "-an", "-c:v", "copy", *fmt, str(es), timeout=300)
    ref = W/(p.name + ".yuv")
    if not ref.exists(): sh("ffmpeg", "-y", "-v", "error", "-i", str(es), "-pix_fmt", "yuv420p", "-f", "rawvideo", str(ref), timeout=600)
    pr = json.loads(sh("ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height", "-of", "json", str(es)).stdout)["streams"][0]
    w, h = pr["width"], pr["height"]; fsz = w*h + 2*((w+1)//2)*((h+1)//2)
    return es, ref, fsz, ref.stat().st_size // fsz
def os_ms(es):
    t = time.time(); sh("ffmpeg", "-v", "error", "-threads", "1", "-i", str(es), "-f", "null", "-", timeout=600); one = time.time()-t
    return one*1e3
def row(cand, es, ref, fsz, nref):
    try: r = sh(str(BIN), cand, str(es), str(ref), str(fsz), timeout=300).stdout.strip().split("\t")
    except subprocess.TimeoutExpired: return [cand, es.name, "0", "0", "300000", "-", "TIMEOUT"]
    return r if len(r) == 7 else [cand, es.name, "0", "0", "0", "-", "CRASH"]
def main():
    sh("cargo", "build", "--release", cwd=ROOT/"tools/h8f-bench")
    if "--selftest" in sys.argv:
        es, ref, fsz, n = prep(REAL/"mdn-flower.mp4", "h264")
        bad = W/"corrupt.h264"; d = bytearray(es.read_bytes()); 
        for i in range(2000, len(d), 4000): d[i] ^= 0xFF
        bad.write_bytes(d)
        r = row("rusty_h264-decoder", bad, ref, fsz, n); print("corrupt stream:", r)
        r2 = row("rusty_h264-decoder", es, W/"corrupt.h264", fsz, n); print("wrong reference:", r2)
        ok = (r[6] != "OK" or r[3] != r[2]) and r2[3] == "0"
        print("SELFTEST", "OK (both go red)" if ok else "FAIL (gate cannot go red)"); sys.exit(0 if ok else 1)
    rows = []
    for kind, p, codec in FILES:
        if not p.exists(): print("missing", p); continue
        es, ref, fsz, n = prep(p, codec); osms = os_ms(es)
        for c in {"h264": H264, "vp8": VP8, "vp9": VP9}[codec]:
            r = row(c, es, ref, fsz, n)
            frames, exact = int(r[2]), int(r[3])
            full = r[6] == "OK" and frames == n and exact == n
            rows.append([kind, p.name, codec, c, str(n), r[2], r[3], r[4], r[5], f"{osms/n:.2f}", "PASS" if full else "FAIL:"+r[6], PIN])
            print("\t".join(rows[-1]), flush=True)
    hdr = "kind\tfile\tcodec\tcandidate\tref_frames\tdecoded\tbit_exact\ttotal_ms\tms_per_frame\tffmpeg_1thread_ms_per_frame\tverdict\tchrome_ver"
    (ROOT/"docs/sprint/MEDIA-H8F.tsv").write_text(hdr+"\n"+"\n".join("\t".join(r) for r in rows)+"\n")
main()
