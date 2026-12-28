# PEAK.7.a — qemu-x86_64 `-cpu qemu64` (no AVX) vs native AVX2 on the PEAK.1 corpus

chrome_ver=145.0.7632.116 (MANUK_CHROME_PIN). Host: Ryzen 9 5900X. Binary: `target/release/manuk` built from the shared tree
at 2026-12-28 09:0x (HEAD 28d7833cf plus the foreign WIP listed in `git status`; none of it is in `engine/paint`).

## What the gate is

`scripts/peak7a-qemu-corpus.sh [binary]` renders every `ok` page of `docs/perf/cpu-fixtures.tsv` (local copies under
`target/cpu-fixtures`, PEAK.1 corpus) at 1280x800, with `MANUK_DETERMINISTIC=1`:

- native1, native2: host CPU, AVX2 selected at runtime (`engine/paint/src/simd.rs`)
- qemu: `qemu-x86_64-static -cpu qemu64` (no AVX; the scalar path is the only one taken)

Pages are compared by decoded RGBA pixels (`scripts/peak7a-pixdiff.py`), since PNG byte streams differ between identical
runs. A page whose two native runs disagree is UNCONTROLLED and not scored. A synthetic alpha probe is scored as well.

## Result (clean binary)

```
p01 IDENTICAL   p02 IDENTICAL   p03 LOAD-FAIL(native rc=1)   p05 IDENTICAL   p06 UNCONTROLLED
p07 IDENTICAL   p08 IDENTICAL   p09 IDENTICAL   p11 IDENTICAL   p12 IDENTICAL
p13 UNCONTROLLED   p14 IDENTICAL   p15 IDENTICAL   probe IDENTICAL
summary: identical=11 diff=0 uncontrolled=2 load_fail=1   (exit 0)
```

- 11 of 13 loadable corpus pages render to identical pixels under qemu64 and native AVX2.
- p03 (www.mobile.bg) fails in both arms: `file://` read rejects the windows-1251 page
  (`stream did not contain valid UTF-8`; the page declares `<meta charset=windows-1251>`). Engine bug, follow-up PEAK.7.a.a.
- p06 (puentedemando) and p13 (react.dev) are not reproducible run-to-run even natively under `MANUK_DETERMINISTIC=1`
  (p13 was identical in one batch and differed in the next; p06 differed by ~8.4k pixels in every batch). Their qemu
  output cannot be scored against a native reference that does not reproduce itself. Follow-up PEAK.7.a.b.

## Red control

Mutant: `engine/paint/src/simd.rs`, AVX2 body `_mm256_set1_epi16(128)` -> `127` (the scalar path is untouched).
Same script, mutant binary:

```
probe    DIFF(qemu vs native: DIFF pixels=1542 maxchan=1)
summary: identical=11 diff=1 uncontrolled=1 load_fail=1   (exit 1)
```

The probe goes red. The 13 corpus pages do **not** go red under the mutant: the broken rounding only changes pixels where
a semi-transparent image pixel hits a rounding boundary, and no corpus page exercises that (corpus renders of the mutant
are identical to clean native). So the red control is proven on a deliberately-broken input (the probe), not on the corpus.

Other checks on the probe (deterministic mode, 800x600, `file://`):

| arm | vs clean native |
|---|---|
| clean native, second run | IDENTICAL |
| mutant native (AVX2 wrong) | DIFF 1542 px, max 1 |
| `MANUK_NO_SIMD=1` clean | IDENTICAL |
| qemu64 clean (scalar) | IDENTICAL |

A second probe (every pixel rgba(1,1,1,128), where clean gives 128 and the mutant 127 in each channel) differs on all
65536 pixels under the mutant and is identical under qemu64 and `MANUK_NO_SIMD=1`.

## Path check (no AVX reaches the kernel)

`manuk_paint` unit-test binary, `simd::bench` (prints the dispatched path):

| host | `scalar` line | `dispatch` line |
|---|---|---|
| native | `scalar (avx2)` 8.43 ms med | `dispatch (avx2)` 1.77 ms med |
| native, `MANUK_NO_SIMD=1` | `scalar(forced)` | `scalar(forced)` 7.53 ms med |
| qemu64 | `scalar (scalar)` 43.11 ms med | `dispatch (scalar)` 42.16 ms med |

Under qemu64 the dispatcher selects `scalar`, and the three `simd::tests` pass (exhaustive 65536-pair tiny-skia check).
The timings are illustrative only: this is not a SCOREBOARD claim and not a speed claim.

## Deviations from the pre-registered gate text (stated, not hidden)

- **Not a musl/static binary.** Only `x86_64-unknown-linux-gnu` is installed; a musl target means a full workspace
  rebuild (mozjs included), which this node did not do. The glibc binary runs under qemu-user with the host's
  x86-64 libraries (`qemu-x86_64-static`, not `-L`), so the CPU-feature question is answered but the static-link part is
  not. Follow-up PEAK.7.a.c.
- **Install.** `qemu-user-static` 9.0.2 installed via apt on this box (it was missing when PEAK.7 ran).
- **Corpus.** 13 of 15 fixture pages are recorded locally; mkp.gem.gov.in and virtual.lapampa.edu.ar stay unrecorded (PEAK.1.4.a).
- **Byte-identity** is decoded-pixel identity. PNG encoder output differs between identical runs, so bytes cannot be the test.

## Reproduce

```
sudo apt-get install -y qemu-user-static
MANUK_CHROME_PIN=145.0.7632.116 scripts/peak7a-qemu-corpus.sh target/release/manuk    # expect exit 0
# red: build with the AVX2 constant changed to 127 (sed on engine/paint/src/simd.rs, then revert), then
MANUK_CHROME_PIN=145.0.7632.116 scripts/peak7a-qemu-corpus.sh <mutant>                 # expect exit 1, probe DIFF
```
