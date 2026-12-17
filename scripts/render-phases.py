#!/usr/bin/env python3
"""USABLE.1.b.a.a.a.b.a.a: attribute a `manuk render` wall to named stages.

Usage: render-phases.py WALL_S LOG [WALL_S LOG ...]

LOG is the merged stdout+stderr of one `manuk render ... --gui-path` run made with
MANUK_RENDER_PHASES=1 (and, for the split, MANUK_CASCADE_PROFILE=1 MANUK_LAYOUT_PROFILE=1).
WALL_S is that run's external wall (e.g. /usr/bin/time %e).

Each `RENDER PHASE name=.. ms=..` line closes a stage; the CASCADE/LAYOUT PHASES lines printed
before it are charged to that stage, so `other` = stage wall - cascade - layout (scripts, fetch,
decode, raster, idle waits ...), and `idle` = stage wall - process CPU in it (cpu_ms, all threads:
network waits, timers, drains). Prints one table per run and `attributed_pct` = sum of named
stages / WALL_S. A log without MANUK_RENDER_PHASES attributes 0.
"""
import re
import sys

ANSI = re.compile(r"\x1b\[[0-9;]*m")


def total_ms(line):
    m = re.search(r"total_ms=([\d.]+)", line)
    return float(m.group(1)) if m else 0.0


def parse(path):
    stages = []  # (name, wall_ms, cascade_ms, layout_ms, cascade_n, layout_n, cpu_ms)
    c = lay = 0.0
    cn = ln = 0
    for line in ANSI.sub("", open(path, errors="replace").read()).splitlines():
        if "CASCADE PHASES" in line:
            c += total_ms(line)
            cn += 1
        elif "LAYOUT PHASES" in line:
            lay += total_ms(line)
            ln += 1
        elif "RENDER PHASE name=" in line:
            m = re.search(r"name=(\S+) ms=([\d.]+)", line)
            cpu = re.search(r"cpu_ms=([\d.]+)", line)
            cpu = float(cpu.group(1)) if cpu else float("nan")
            stages.append((m.group(1), float(m.group(2)), c, lay, cn, ln, cpu))
            c = lay = 0.0
            cn = ln = 0
    return stages


def main(argv):
    if len(argv) < 2 or len(argv) % 2:
        sys.exit(__doc__)
    worst = None
    for i in range(0, len(argv), 2):
        wall_s, path = float(argv[i]), argv[i + 1]
        stages = parse(path)
        named = sum(s[1] for s in stages)
        pct = 100.0 * named / (wall_s * 1000.0)
        worst = pct if worst is None else min(worst, pct)
        print(f"== {path}: wall {wall_s:.1f} s, named stages {named / 1000:.1f} s, attributed_pct={pct:.1f}")
        if stages:
            print(f"  {'stage':<36}{'wall_s':>8}{'cascade_s':>10}{'layout_s':>9}{'other_s':>9}{'cpu_s':>8}{'idle_s':>8}{'passes':>8}")
        tw = tc = tl = tu = 0.0
        for name, w, c, lay, cn, ln, cpu in stages:
            o = w - c - lay
            tw, tc, tl, tu = tw + w, tc + c, tl + lay, tu + cpu
            print(
                f"  {name:<36}{w / 1000:>8.2f}{c / 1000:>10.2f}{lay / 1000:>9.2f}{o / 1000:>9.2f}"
                f"{cpu / 1000:>8.2f}{max(w - cpu, 0) / 1000:>8.2f}{cn:>5}/{ln}"
            )
        if stages:
            print(
                f"  {'TOTAL':<36}{tw / 1000:>8.2f}{tc / 1000:>10.2f}{tl / 1000:>9.2f}{(tw - tc - tl) / 1000:>9.2f}"
                f"{tu / 1000:>8.2f}"
            )
    print(f"min_attributed_pct={worst:.1f}")


if __name__ == "__main__":
    main(sys.argv[1:])
