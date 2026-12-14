#!/usr/bin/env python3
"""Bursty memory+CPU load for the F2 stability gate (scripts/f2-stability-gate.sh).

N workers each alternate, at random, between copying a 32 MB buffer (L3 and memory-bus pressure),
an integer spin (core/SMT/clock pressure) and sleeping. Bursts are 50-600 ms, the scale of one bench
run, so they land on the large page and not the mid page (or the reverse). That is the case that
turned the wall red on an unchanged tree.

    f2-load.py [workers] [max_seconds]
"""
import multiprocessing as mp
import random
import sys
import time


def worker(deadline):
    src = bytearray(32 * 1024 * 1024)
    dst = bytearray(len(src))
    parent = mp.parent_process()
    while time.time() < deadline and parent.is_alive():
        kind = random.choice(("mem", "mem", "cpu", "idle"))
        end = time.time() + random.uniform(0.05, 0.6)
        if kind == "idle":
            time.sleep(end - time.time() if end > time.time() else 0)
            continue
        while time.time() < end:
            if kind == "mem":
                dst[:] = src
            else:
                sum(range(20000))


if __name__ == "__main__":
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 12
    deadline = time.time() + (float(sys.argv[2]) if len(sys.argv) > 2 else 600)
    procs = [mp.Process(target=worker, args=(deadline,), daemon=True) for _ in range(n)]
    for p in procs:
        p.start()
    for p in procs:
        p.join()
