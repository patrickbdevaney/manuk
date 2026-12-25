"""FL.A7.b.a.a.a.a.a.a.a (seed 2 replicate): run a6 seq (runpy wrapper: bench/conc/bisect.py shadows the stdlib when bench/conc is sys.path[0]).
usage: run.py OUT   env A6_RETRY_400=reorder for the with-retry arm"""
import runpy, sys, os, statistics, random, re, tempfile, threading
sys.path.append("/home/patrickd/manuk/bench/conc"); sys.argv = ["a6.py", "seq", "--arms", "pw-proc", "--reps", "12", "--seed", "2", "--ab-retry", "--out", sys.argv[1],
  "--keys"] + [f"GROQ_API_KEY_{n}" for n in (1,3,5,9,10,11,12,13,14,15,16,17)]
runpy.run_path("/home/patrickd/manuk/bench/conc/a6.py", run_name="__main__")
