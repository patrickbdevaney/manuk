#!/usr/bin/env python3
# PEAK.7.a: compare two PNGs by decoded RGBA pixels (PNG byte streams differ between runs even when pixels match).
# Run as `python3 -I scripts/peak7a-pixdiff.py A.png B.png`. Exit 0 identical, 2 differ, 1 size mismatch / unreadable.
import sys
from PIL import Image

try:
    a = Image.open(sys.argv[1]).convert("RGBA")
    b = Image.open(sys.argv[2]).convert("RGBA")
except Exception as e:  # missing or undecodable file
    print("UNREADABLE", e)
    sys.exit(1)
if a.size != b.size:
    print("SIZE", a.size, b.size)
    sys.exit(1)
ba, bb = a.tobytes(), b.tobytes()
if ba == bb:
    print("IDENTICAL", a.size)
    sys.exit(0)
# Note: ImageChops.difference(...).getbbox() on RGBA only tests the alpha band, so compare bytes directly.
n = mx = 0
for i in range(0, len(ba), 4):
    d = max(abs(ba[i + k] - bb[i + k]) for k in range(4))
    if d:
        n += 1
        mx = max(mx, d)
print("DIFF pixels=%d maxchan=%d" % (n, mx))
sys.exit(2)
