#!/usr/bin/env python3
"""wpt-js-aperture — the JS-platform WPT aperture (W7.J0), as a checked TSV.

  wpt-js-aperture.py build <logdir>   # parse `manuk-wpt wpt <area>` logs -> docs/sprint/w7/WPT-JS-APERTURE.tsv
  wpt-js-aperture.py check [tsv]      # exit 1 unless every area is present and self-consistent

Columns: area, files, pass, total, pct, hang_crash, timeouts, chrome_ver. chrome_ver is $MANUK_CHROME_PIN;
`check` refuses rows whose chrome_ver differs from it (numbers under different pins are never diffed).
"""
import os
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TSV = ROOT / "docs/sprint/w7/WPT-JS-APERTURE.tsv"
AREAS = ["fetch", "streams", "IndexedDB", "workers", "service-workers",
         "shadow-dom", "html/webappapis", "custom-elements"]
HDR = ["area", "files", "pass", "total", "pct", "hang_crash", "timeouts", "chrome_ver"]


def parse(path: Path) -> dict:
    t = re.sub(r"\x1b\[[0-9;]*m", "", path.read_text())
    m = re.search(r"FILES\s+(\d+)\s+subtests\s+(\d+)/(\d+)", t)
    hc = re.search(r"HANG/CRASH (\d+)", t)
    to = re.search(r"TH_TIMEOUT (\d+)", t)
    if not m or not hc or not to:
        raise SystemExit(f"{path}: no verdict line (instrument fault, not a score)")
    files, p, tot = map(int, m.groups())
    return dict(files=files, pass_=p, total=tot, hc=int(hc.group(1)), to=int(to.group(1)))


def build(logdir: Path) -> None:
    pin = os.environ.get("MANUK_CHROME_PIN", "")
    if not pin:
        raise SystemExit("MANUK_CHROME_PIN unset")
    out = [HDR]
    for a in AREAS:
        r = parse(logdir / (a.replace("/", "_") + ".txt"))
        pct = f"{100 * r['pass_'] / r['total']:.1f}" if r["total"] else "0.0"
        out.append([a, str(r["files"]), str(r["pass_"]), str(r["total"]), pct,
                    str(r["hc"]), str(r["to"]), pin])
    TSV.write_text("\n".join("\t".join(x) for x in out) + "\n")
    print(f"wrote {TSV.relative_to(ROOT)} ({len(out) - 1} areas)")


def check(path: Path) -> int:
    pin = os.environ.get("MANUK_CHROME_PIN", "")
    rows = [l.split("\t") for l in path.read_text().splitlines()]
    errs = []
    if rows[0] != HDR:
        errs.append("bad header")
    seen = {r[0] for r in rows[1:] if r}
    for a in AREAS:
        if a not in seen:
            errs.append(f"area missing: {a}")
    for r in rows[1:]:
        if len(r) != len(HDR):
            errs.append(f"{r[0] if r else '?'}: {len(r)} columns"); continue
        d = dict(zip(HDR, r))
        f, p, t = int(d["files"]), int(d["pass"]), int(d["total"])
        if f > 0 and t == 0:
            errs.append(f"{d['area']}: {f} files but 0 subtests = instrument fault")
        if p > t:
            errs.append(f"{d['area']}: pass {p} > total {t}")
        if pin and d["chrome_ver"] != pin:
            errs.append(f"{d['area']}: chrome_ver {d['chrome_ver']} != pin {pin}")
    for e in errs:
        print("FAIL", e)
    print("OK" if not errs else f"{len(errs)} problem(s)")
    return 1 if errs else 0


if __name__ == "__main__":
    if len(sys.argv) >= 3 and sys.argv[1] == "build":
        build(Path(sys.argv[2]))
    elif len(sys.argv) >= 2 and sys.argv[1] == "check":
        sys.exit(check(Path(sys.argv[2]) if len(sys.argv) > 2 else TSV))
    else:
        raise SystemExit(__doc__)
