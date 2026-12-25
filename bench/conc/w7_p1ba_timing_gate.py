"""FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a.a.a.a.a.a.a: gate for the phase-timing-off keep-alive wall.

usage: w7_p1ba_timing_gate.py <off.tsv> <stamped.tsv>
Reads the `client_wall` rows (stamped run, MANUK_PHASE_TIMING=1) and the `phase_timing_off_client_wall_p50_ms:median_of_runs`
row (MANUK_P1BA_PHASE_TIMING=off). Exit 0 only if the stamped median client_wall is strictly higher than the timing-off median.
Red case: pass the two files swapped (the timing-off file as the stamped arm) and the gate exits 1.
"""
import statistics, sys

def off_median(path):
    for l in open(path):
        f = l.rstrip("\n").split("\t")
        if len(f) >= 4 and f[2] == "phase_timing_off_client_wall_p50_ms:median_of_runs":
            return float(f[3])
    sys.exit(f"{path}: no timing-off median row")

def stamped_median(path):
    vals = []
    for l in open(path):
        f = l.rstrip("\n").split("\t")
        if len(f) >= 4 and f[2] == "client_wall": vals.append(float(f[3]))
    if not vals: sys.exit(f"{path}: no client_wall rows")
    return statistics.median(vals), vals

if __name__ == "__main__":
    off = off_median(sys.argv[1])
    st, vals = stamped_median(sys.argv[2])
    ok = st > off
    print(f"timing_off_p50_ms(median_of_runs)\t{off:.3f}")
    print(f"stamped_client_wall_p50_ms(runs={len(vals)})\t{st:.3f}\t{vals}")
    print(f"gate: stamped > timing_off\t{'PASS' if ok else 'FAIL'}")
    sys.exit(0 if ok else 1)
