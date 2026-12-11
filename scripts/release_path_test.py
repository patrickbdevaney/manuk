#!/usr/bin/env python3
"""Tests for scripts/release_path.py's PE and Mach-O `.dep-v0` readers (W7.S2.b.a.a). Stdlib only.

Images are synthesized in memory with the exact on-disk layouts the readers claim to parse, so the tests run on
any host without a cross toolchain. The real-binary proof (cargo-auditable PE/Mach-O built with cargo-zigbuild)
is run by hand and recorded in docs/sprint/JOURNAL.md; set RELEASE_PATH_SAMPLES=<dir> to also run it here.
Run with: python3 -I scripts/release_path_test.py
"""
import importlib.util
import json
import os
import struct
import sys
import tempfile
import unittest
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("release_path", os.path.join(HERE, "release_path.py"))
rp = importlib.util.module_from_spec(spec)
spec.loader.exec_module(rp)

PKGS = {"packages": [{"name": "serde_json", "version": "1.0.157", "source": "crates.io"},
                     {"name": "rp-sample", "version": "0.1.0", "source": "local"}]}


def payload(doc=PKGS):
    # cargo-auditable writes zlib(JSON); the section is then zero-padded to the section's raw size
    return zlib.compress(json.dumps(doc).encode())


def pe_image(sect_name=b".dep-v0", body=None, pad=0x100):
    """MZ + PE\\0\\0 + COFF header (0 optional-header bytes) + two sections: .text and the dep section."""
    body = payload() if body is None else body
    e_lfanew = 0x40
    coff = struct.pack("<HHIIIHH", 0x8664, 2, 0, 0, 0, 0, 0x22)  # Machine, NumberOfSections=2, ...
    hdr = bytearray(e_lfanew + 4 + len(coff) + 2 * 40)
    hdr[0:2] = b"MZ"
    struct.pack_into("<I", hdr, 0x3C, e_lfanew)
    hdr[e_lfanew:e_lfanew + 4] = b"PE\0\0"
    hdr[e_lfanew + 4:e_lfanew + 4 + len(coff)] = coff
    raw_text, raw_dep = 0x400, 0x600
    sec_text = struct.pack("<8sIIIIIIHHI", b".text\0\0\0", 16, 0x1000, 16, raw_text, 0, 0, 0, 0, 0x60000020)
    padded = body + b"\0" * pad
    sec_dep = struct.pack("<8sIIIIIIHHI", sect_name.ljust(8, b"\0"), len(padded), 0x2000, len(padded),
                          raw_dep, 0, 0, 0, 0, 0x40000040)
    off = e_lfanew + 4 + len(coff)
    hdr[off:off + 40] = sec_text
    hdr[off + 40:off + 80] = sec_dep
    img = bytearray(max(raw_dep + len(padded), len(hdr)))
    img[:len(hdr)] = hdr
    img[raw_text:raw_text + 16] = b"\xc3" * 16
    img[raw_dep:raw_dep + len(padded)] = padded
    return bytes(img)


def macho_image(sect_name=b".dep-v0", seg=b"__DATA", body=None, pad=0x40):
    """Thin MH_MAGIC_64 image: one LC_SEGMENT_64 carrying __text and the dep section (80-byte section_64s)."""
    body = payload() if body is None else body
    padded = body + b"\0" * pad
    sections = [(b"__text", b"__TEXT", 0x200, 16), (sect_name, seg, 0x400, len(padded))]
    cmd_size = 72 + 80 * len(sections)
    hdr = struct.pack("<IIIIIIII", 0xFEEDFACF, 0x0100000C, 0, 2, 1, cmd_size, 0, 0)
    seg_cmd = struct.pack("<II16sQQQQIIII", 0x19, cmd_size, b"__DATA", 0x1000, 0x2000, 0, 0, 7, 3,
                          len(sections), 0)
    secs = b""
    for name, segname, offset, size in sections:
        secs += struct.pack("<16s16sQQIIIIIIII", name.ljust(16, b"\0"), segname.ljust(16, b"\0"),
                            0x1000, size, offset, 2, 0, 0, 0, 0, 0, 0)
    img = bytearray(0x800)
    img[:32] = hdr
    img[32:32 + cmd_size] = seg_cmd + secs
    img[0x400:0x400 + len(padded)] = padded
    img[0x200:0x210] = b"\xc3" * 16
    return bytes(img)


def write(td, name, data):
    p = os.path.join(td, name)
    with open(p, "wb") as f:
        f.write(data)
    return p


class PeReader(unittest.TestCase):
    def test_reads_dep_section(self):
        with tempfile.TemporaryDirectory() as td:
            pkgs = rp.embedded(write(td, "a.exe", pe_image()))
            self.assertEqual([(p["name"], p["version"]) for p in pkgs],
                             [("serde_json", "1.0.157"), ("rp-sample", "0.1.0")])

    def test_renamed_section_is_red(self):  # mutant: the dep section is named something else
        with tempfile.TemporaryDirectory() as td:
            with self.assertRaises(SystemExit) as c:
                rp.embedded(write(td, "a.exe", pe_image(sect_name=b".dep-x")))
            self.assertIn("no .dep-v0 section", str(c.exception))

    def test_truncated_payload_is_red(self):  # mutant: the stream is cut before its end marker
        with tempfile.TemporaryDirectory() as td:
            body = payload()[:-6]
            with self.assertRaises(SystemExit) as c:
                rp.embedded(write(td, "a.exe", pe_image(body=body, pad=0)))
            self.assertIn("undecodable", str(c.exception))

    def test_truncated_file_is_red(self):  # mutant: the file ends inside the section
        with tempfile.TemporaryDirectory() as td:
            img = pe_image()
            with self.assertRaises(SystemExit) as c:
                rp.embedded(write(td, "a.exe", img[:0x500]))
            self.assertIn("unreadable image", str(c.exception))

    def test_mz_without_pe_signature_is_red(self):
        with tempfile.TemporaryDirectory() as td:
            img = bytearray(pe_image())
            img[0x40:0x44] = b"XX\0\0"
            with self.assertRaises(SystemExit) as c:
                rp.embedded(write(td, "a.exe", bytes(img)))
            self.assertIn("PE signature", str(c.exception))


class MachoReader(unittest.TestCase):
    def test_reads_dep_section(self):
        with tempfile.TemporaryDirectory() as td:
            pkgs = rp.embedded(write(td, "m", macho_image()))
            self.assertEqual(len(pkgs), 2)

    def test_renamed_section_is_red(self):  # mutant: section present but named differently
        with tempfile.TemporaryDirectory() as td:
            with self.assertRaises(SystemExit) as c:
                rp.embedded(write(td, "m", macho_image(sect_name=b".dep-q")))
            self.assertIn("no .dep-v0 section", str(c.exception))

    def test_wrong_segment_is_red(self):  # mutant: .dep-v0 moved out of __DATA into __TEXT
        with tempfile.TemporaryDirectory() as td:
            with self.assertRaises(SystemExit) as c:
                rp.embedded(write(td, "m", macho_image(seg=b"__TEXT")))
            self.assertIn("no .dep-v0 section", str(c.exception))

    def test_fat_binary_is_red_not_silent(self):
        with tempfile.TemporaryDirectory() as td:
            img = bytearray(macho_image())
            img[0:4] = b"\xca\xfe\xba\xbe"
            with self.assertRaises(SystemExit) as c:
                rp.embedded(write(td, "m", bytes(img)))
            self.assertIn("fat/universal", str(c.exception))

    def test_truncated_payload_is_red(self):
        with tempfile.TemporaryDirectory() as td:
            with self.assertRaises(SystemExit):
                rp.embedded(write(td, "m", macho_image(body=payload()[:-6], pad=0)))


class SampleBinaries(unittest.TestCase):
    """Real cargo-auditable images, when RELEASE_PATH_SAMPLES points at a dir holding rp-sample.exe / rp-sample."""

    def test_samples(self):
        d = os.environ.get("RELEASE_PATH_SAMPLES")
        if not d:
            self.skipTest("RELEASE_PATH_SAMPLES not set")
        for name in ("rp-sample.exe", "rp-sample-macho"):
            p = os.path.join(d, name)
            if os.path.exists(p):
                self.assertGreaterEqual(len(rp.embedded(p)), 2, name)


if __name__ == "__main__":
    unittest.main(verbosity=2)
