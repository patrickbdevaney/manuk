"""Score the paired retry A/B. The runs.tsv arm column lacks the +retry suffix (fixed in a6.py after this run), so the per-group
condition order is replayed from the same seeded rng that cmd_seq used. usage: score.py OUTDIR [SEED=1] [--swap]
--swap relabels the conditions (the mutation that must turn the verdict non-green)."""
import csv, random, sys, collections, os
sys.path.append("/home/patrickd/manuk/bench/conc")
import statistics; import layer2
d = sys.argv[1]; SEED = int(sys.argv[2]) if len(sys.argv) > 2 and sys.argv[2].isdigit() else 1; SWAP = "--swap" in sys.argv
rs = list(csv.DictReader(open(os.path.join(d, "a6-runs.tsv")), delimiter="\t"))
rng = random.Random(SEED); groups = [(t, r) for r in range(1, 13) for t in layer2.TASKS]; rng.shuffle(groups)
seq = []
for g in groups:
    rng.shuffle(["pw-proc"]); seq += [(g, c) for c in rng.sample([False, True], 2)]
assert len(seq) == len(rs)
P = collections.defaultdict(dict)
for (g, c), r in zip(seq, rs):
    c = (not c) if SWAP else c
    assert (r["task"], int(r["rep"])) == g; P[g]["with" if c else "wo"] = r
is400 = lambda r: r["status"] == "infra" and "http 400" in r["note"]
n400 = cl = pw = pwo = wo400 = w400 = 0
for v in P.values():
    pw += v["with"]["success"] == "1"; pwo += v["wo"]["success"] == "1"; w400 += is400(v["with"])
    if is400(v["wo"]): n400 += 1; cl += not is400(v["with"])
print(f"pairs {len(P)} without-400 {n400} with-400-total {w400} cleared {cl} pass with {pw} without {pwo}")
print("green" if n400 >= 3 and cl * 3 >= n400 * 2 and pw >= pwo else ("BLOCKED(<3 400s)" if n400 < 3 else "RED"))
