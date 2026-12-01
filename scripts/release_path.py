#!/usr/bin/env python3
"""W7.S2.b release-path checks (Track F). Pure stdlib + jsonschema; run with `python3 -I`.

  deps BIN            decode the cargo-auditable `.dep-v0` ELF section of BIN (zlib-compressed JSON) and print
                      one `name version` line per embedded package; exit 1 if the section is absent/undecodable.
  sbom SBOM           validate SBOM against the vendored CycloneDX 1.3 JSON schema (scripts/schema/cyclonedx) and
                      require >= --min components; exit 1 otherwise.
  cover BIN SBOM      every registry crate embedded in BIN must appear (name@version) in SBOM; exit 1 on a miss.

The `.dep-v0` format is cargo-auditable's documented one: section `.dep-v0`, zlib(JSON {"packages": [...]}).
"""
import argparse, json, os, subprocess, sys, tempfile, zlib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SCHEMA_DIR = os.path.join(ROOT, "scripts", "schema", "cyclonedx")


def embedded(bin_path):
    with tempfile.TemporaryDirectory() as td:
        out = os.path.join(td, "dep-v0")
        r = subprocess.run(["objcopy", "--dump-section", f".dep-v0={out}", bin_path, os.path.join(td, "scratch")],
                           capture_output=True, text=True)
        if r.returncode != 0 or not os.path.exists(out):
            raise SystemExit(f"release-path: {bin_path}: no .dep-v0 section (not built with cargo auditable)"
                             f" [{r.stderr.strip()[:200]}]")
        raw = open(out, "rb").read()
    try:
        doc = json.loads(zlib.decompress(raw))
    except Exception as e:  # noqa: BLE001 - any decode failure is a gate failure
        raise SystemExit(f"release-path: {bin_path}: .dep-v0 present but undecodable: {e}")
    pkgs = doc.get("packages") or []
    if not pkgs:
        raise SystemExit(f"release-path: {bin_path}: .dep-v0 holds no packages")
    return pkgs


def sbom_components(doc):
    out, stack = [], list(doc.get("components") or [])
    while stack:
        c = stack.pop()
        out.append(c)
        stack.extend(c.get("components") or [])
    return out


def load_sbom(path, min_components):
    import jsonschema  # local import: `deps` must work without it
    from referencing import Registry, Resource
    schema = json.load(open(os.path.join(SCHEMA_DIR, "bom-1.3.schema.json")))
    spdx = json.load(open(os.path.join(SCHEMA_DIR, "spdx.schema.json")))
    reg = Registry().with_resources([
        ("spdx.schema.json", Resource.from_contents(spdx)),
        ("http://cyclonedx.org/schema/spdx.schema.json", Resource.from_contents(spdx)),
    ])
    try:
        doc = json.load(open(path))
    except Exception as e:  # noqa: BLE001
        raise SystemExit(f"release-path: {path}: not JSON: {e}")
    v = jsonschema.Draft7Validator(schema, registry=reg)
    errs = sorted(v.iter_errors(doc), key=lambda e: list(e.path))
    if errs:
        for e in errs[:5]:
            print(f"release-path: schema: /{'/'.join(map(str, e.path))}: {e.message[:160]}", file=sys.stderr)
        raise SystemExit(f"release-path: {path}: {len(errs)} CycloneDX 1.3 schema violation(s)")
    if doc.get("bomFormat") != "CycloneDX" or doc.get("specVersion") != "1.3":
        raise SystemExit(f"release-path: {path}: bomFormat/specVersion {doc.get('bomFormat')}/{doc.get('specVersion')}")
    comps = sbom_components(doc)
    if len(comps) < min_components:
        raise SystemExit(f"release-path: {path}: {len(comps)} components < required {min_components}")
    return doc, comps


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    d = sub.add_parser("deps"); d.add_argument("bin")
    s = sub.add_parser("sbom"); s.add_argument("sbom"); s.add_argument("--min", type=int, default=500)
    c = sub.add_parser("cover"); c.add_argument("bin"); c.add_argument("sbom")
    a = ap.parse_args()
    if a.cmd == "deps":
        pkgs = embedded(a.bin)
        for p in sorted(pkgs, key=lambda p: (p["name"], p["version"])):
            print(p["name"], p["version"], p.get("source", ""))
        print(f"release-path: {len(pkgs)} packages embedded in {a.bin}", file=sys.stderr)
    elif a.cmd == "sbom":
        _, comps = load_sbom(a.sbom, a.min)
        print(f"release-path: {a.sbom}: valid CycloneDX 1.3, {len(comps)} components")
    elif a.cmd == "cover":
        pkgs = embedded(a.bin)
        _, comps = load_sbom(a.sbom, 0)
        have = {(c.get("name"), c.get("version")) for c in comps}
        reg = [p for p in pkgs if p.get("source") == "crates.io"]
        miss = sorted({(p["name"], p["version"]) for p in reg} - have)
        for n, v in miss[:20]:
            print(f"release-path: embedded {n}@{v} missing from SBOM", file=sys.stderr)
        if miss:
            raise SystemExit(f"release-path: {len(miss)} of {len(reg)} embedded registry crates missing from SBOM")
        print(f"release-path: all {len(reg)} embedded registry crates are in the SBOM")


if __name__ == "__main__":
    main()
