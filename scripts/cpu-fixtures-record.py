#!/usr/bin/env python3
"""PEAK.1.4: record the cpu-profile pages into local fixtures so timing runs do not depend on the network.

usage: cpu-fixtures-record.py [--root target/cpu-fixtures] [--manifest docs/perf/cpu-fixtures.tsv]

For every URL in cpu-profile.py's list (10 baseline + 5 heavy) it runs `wget -p -k -E -H` into
<root>/pNN/, finds the saved main document, and writes one manifest row per page:
    origin_url <TAB> local_rel (relative to <root>, '' if not recorded) <TAB> status
status is `ok` (main document saved), or `unrecorded: <why>` (wget got no document). The fixture tree itself is
NOT committed (puentedemando alone is 28 MB); the manifest and the baseline band are.
"""
import argparse, importlib.util, os, shutil, subprocess, sys, urllib.parse

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
UA = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/145.0 Safari/537.36"


def pages():
    spec = importlib.util.spec_from_file_location("cpu_profile", os.path.join(ROOT, "scripts", "cpu-profile.py"))
    m = importlib.util.module_from_spec(spec); spec.loader.exec_module(m)
    return m.urls()


def main_doc(d, url):
    """wget -E rules: '/' -> index.html, extensionless text -> .html; host directory first."""
    u = urllib.parse.urlsplit(url)
    path = urllib.parse.unquote(u.path)
    cands = []
    if path in ("", "/"):
        cands.append(f"{u.netloc}/index.html")
    else:
        p = path.lstrip("/")
        cands += [f"{u.netloc}/{p}", f"{u.netloc}/{p}.html", f"{u.netloc}/{p}/index.html"]
    for c in cands:
        if os.path.isfile(os.path.join(d, c)):
            return c
    return None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", default=f"{ROOT}/target/cpu-fixtures")
    ap.add_argument("--manifest", default=f"{ROOT}/docs/perf/cpu-fixtures.tsv")
    ap.add_argument("--only", help="record only URLs containing this substring")
    a = ap.parse_args()
    rows = []
    for i, url in enumerate(pages(), 1):
        slug = f"p{i:02d}"
        if a.only and a.only not in url:
            continue
        d = os.path.join(a.root, slug)
        shutil.rmtree(d, ignore_errors=True); os.makedirs(d)
        try:
            r = subprocess.run(["wget", "-q", "-p", "-k", "-E", "-H", "-e", "robots=off", "-U", UA,
                                "--timeout=20", "--tries=2", "-P", d, url],
                               capture_output=True, text=True, timeout=300)
            rc = r.returncode
        except subprocess.TimeoutExpired:
            rc = "timeout"
        main = main_doc(d, url)
        if main:
            rows.append((url, f"{slug}/{main}", "ok"))
        else:
            rows.append((url, "", f"unrecorded: wget rc={rc}"))
        print(f"{slug} {url} -> {main or 'NONE'} (wget rc={rc})", file=sys.stderr, flush=True)
    if a.only:
        print("--only: manifest not rewritten", file=sys.stderr); return
    with open(a.manifest, "w") as f:
        f.write("# origin_url\tlocal_rel (under target/cpu-fixtures)\tstatus; written by scripts/cpu-fixtures-record.py\n")
        for row in rows:
            f.write("\t".join(row) + "\n")
    print(f"{sum(r[2] == 'ok' for r in rows)}/{len(rows)} pages recorded -> {a.manifest}", file=sys.stderr)


if __name__ == "__main__":
    main()
