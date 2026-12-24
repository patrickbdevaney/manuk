"""FL.A7.b.a.a.a.a verdict. Pre-registered (before any replay): gate set = first 3 captured histories (bad-...-1..3);
a history is cleared when all 3 reordered replays return ok; green = >=2 of 3 cleared.
usage: verdict.py DIR [shuffle|retry]  -- 'retry' applies the same rule to the plain-retry control (ctrl-N.tsv)."""
import math, os, sys
d = sys.argv[1]; mode = sys.argv[2] if len(sys.argv) > 2 else "shuffle"; PIN = os.environ.get("MANUK_CHROME_PIN", "?")
def rows(p): return [l.rstrip("\n").split("\t") for l in open(p)] if os.path.exists(p) else []
cleared = 0; tot = {"shuffle": [0, 0], "plain": [0, 0]}
print(f"chrome_ver={PIN}\tmode={mode}")
for n in range(1, 8):
    sh = rows(f"{d}/replay-{n}.tsv"); ct = rows(f"{d}/ctrl-{n}.tsv")
    plain = [r[1] for r in sh if r[0] == "baseline"] + [r[1] for r in ct]
    shuf = [r[1] for r in sh if r[0].startswith("shuffle")]
    for k, v in (("shuffle", shuf), ("plain", plain)): tot[k][0] += sum(s == "400" for s in v); tot[k][1] += len(v)
    test = shuf if mode == "shuffle" else [r[1] for r in ct if r[0].startswith("retry")]
    ok = sum(s == "ok" for s in test); c = n <= 3 and len(test) == 3 and ok == 3; cleared += c
    print(f"bad-{n}\tgate_set={n <= 3}\t{mode}_ok={ok}/{len(test)}\tcleared={c}\tplain_400={sum(s == '400' for s in plain)}/{len(plain)}\tshuffle_400={sum(s == '400' for s in shuf)}/{len(shuf)}")
a, n1 = tot["shuffle"]; b, n2 = tot["plain"]
# one-sided Fisher exact: P(shuffle 400s <= a) under equal rates
K = a + b; N = n1 + n2; p = sum(math.comb(K, i) * math.comb(N - K, n1 - i) for i in range(0, a + 1)) / math.comb(N, n1)
print(f"all7\tshuffle_400={a}/{n1}\tplain_400={b}/{n2}\tfisher_one_sided_p={p:.2g}")
print(f"GATE {'GREEN' if cleared >= 2 else 'RED'}: {cleared} of 3 gate-set histories cleared ({mode})")
