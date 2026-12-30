#!/usr/bin/env python3
"""W7.S2.b release-path checks (Track F). Pure stdlib + jsonschema; run with `python3 -I`.

  deps BIN            decode the cargo-auditable `.dep-v0` section of BIN (ELF via objcopy; PE section table;
                      thin 64-bit Mach-O `__DATA,.dep-v0`; zlib-compressed JSON) and print
                      one `name version` line per embedded package; exit 1 if the section is absent/undecodable.
  sbom SBOM           validate SBOM against the vendored CycloneDX 1.3 JSON schema (scripts/schema/cyclonedx) and
                      require >= --min components; exit 1 otherwise.
  cover BIN SBOM      every registry crate embedded in BIN must appear (name@version) in SBOM; exit 1 on a miss.

The `.dep-v0` format is cargo-auditable's documented one: section `.dep-v0`, zlib(JSON {"packages": [...]}).
"""
import argparse, json, os, subprocess, sys, tempfile, zlib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SCHEMA_DIR = os.path.join(ROOT, "scripts", "schema", "cyclonedx")


DEP_SECTION = ".dep-v0"


def _u(data, off, n):
    """Little-endian unsigned int at off; a truncated image is a gate failure, not a silent short read."""
    if off < 0 or off + n > len(data):
        raise ValueError(f"truncated at offset {off:#x} (+{n})")
    return int.from_bytes(data[off:off + n], "little")


def _bytes(data, off, n):
    if off < 0 or off + n > len(data):
        raise ValueError(f"section data at {off:#x} (+{n}) runs past end of file")
    return data[off:off + n]


def pe_section(data, name):
    """Raw bytes of PE section `name` (COFF section table; PointerToRawData/SizeOfRawData), or None."""
    pe = _u(data, 0x3C, 4)
    if data[pe:pe + 4] != b"PE\0\0":
        raise ValueError("MZ image without a PE signature")
    nsec, optsz = _u(data, pe + 6, 2), _u(data, pe + 20, 2)
    table = pe + 24 + optsz
    for i in range(nsec):
        h = table + 40 * i
        if data[h:h + 8].rstrip(b"\0") == name.encode():
            return _bytes(data, _u(data, h + 20, 4), _u(data, h + 16, 4))
    return None


def macho_section(data, segname, sectname):
    """Raw bytes of Mach-O section segname,sectname from a thin 64-bit little-endian image, or None."""
    if data[:4] != b"\xcf\xfa\xed\xfe":  # MH_MAGIC_64
        raise ValueError("not a thin 64-bit little-endian Mach-O (fat/universal and 32-bit are unsupported)")
    ncmds, off = _u(data, 16, 4), 32
    for _ in range(ncmds):
        cmd, cmdsize = _u(data, off, 4), _u(data, off + 4, 4)
        if cmdsize < 8:
            raise ValueError("load command with cmdsize < 8")
        if cmd == 0x19:  # LC_SEGMENT_64: 72-byte header, then 80-byte section_64 records
            for j in range(_u(data, off + 64, 4)):
                s = off + 72 + 80 * j
                if (data[s:s + 16].rstrip(b"\0") == sectname.encode()
                        and data[s + 16:s + 32].rstrip(b"\0") == segname.encode()):
                    return _bytes(data, _u(data, s + 48, 4), _u(data, s + 40, 8))
        off += cmdsize
    return None


def embedded(bin_path):
    with open(bin_path, "rb") as f:
        data = f.read()
    if data[:4] == b"\x7fELF":
        raw = elf_section_objcopy(bin_path)
    else:
        try:
            if data[:2] == b"MZ":
                raw = pe_section(data, DEP_SECTION)
            else:
                raw = macho_section(data, "__DATA", DEP_SECTION)
        except ValueError as e:
            raise SystemExit(f"release-path: {bin_path}: unreadable image: {e}")
    if raw is None:
        raise SystemExit(f"release-path: {bin_path}: no {DEP_SECTION} section (not built with cargo auditable)")
    # decompressobj tolerates the zero padding a PE/Mach-O section carries; eof must be reached or the stream is cut.
    z = zlib.decompressobj()
    try:
        text = z.decompress(raw)
    except zlib.error as e:
        raise SystemExit(f"release-path: {bin_path}: {DEP_SECTION} present but undecodable: {e}")
    if not z.eof:
        raise SystemExit(f"release-path: {bin_path}: {DEP_SECTION} present but undecodable: truncated stream")
    try:
        doc = json.loads(text)
    except Exception as e:  # noqa: BLE001 - any decode failure is a gate failure
        raise SystemExit(f"release-path: {bin_path}: {DEP_SECTION} present but undecodable: {e}")
    pkgs = doc.get("packages") or []
    if not pkgs:
        raise SystemExit(f"release-path: {bin_path}: {DEP_SECTION} holds no packages")
    return pkgs


def elf_section_objcopy(bin_path):
    with tempfile.TemporaryDirectory() as td:
        out = os.path.join(td, "dep-v0")
        r = subprocess.run(["objcopy", "--dump-section", f"{DEP_SECTION}={out}", bin_path, os.path.join(td, "scratch")],
                           capture_output=True, text=True)
        if r.returncode != 0 or not os.path.exists(out):
            return None
        return open(out, "rb").read()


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
    schema = json.load(open(os.path.join(SCHEMA_DIR, "bom-1.3.schema.json"), encoding="utf-8"))
    spdx = json.load(open(os.path.join(SCHEMA_DIR, "spdx.schema.json"), encoding="utf-8"))
    reg = Registry().with_resources([
        ("spdx.schema.json", Resource.from_contents(spdx)),
        ("http://cyclonedx.org/schema/spdx.schema.json", Resource.from_contents(spdx)),
    ])
    try:
        doc = json.load(open(path, encoding="utf-8"))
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
