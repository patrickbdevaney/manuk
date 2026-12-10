#!/usr/bin/env bash
# AXES.1 gate: the register must go red on (a) a losing axis with no node, (b) a dead node id,
# (c) a doctored grid (stale AXES.md), (d) a too-short reason, (e) an owning node closed (DONE),
# and (f) AXES.1.d: the disk row must come from its published TSV (remove or doctor it and AXES.md goes stale).
# Each mutant is judged by its specific FAIL message, not by exit status alone.
set -u
cd "$(dirname "$0")/../.."
S=scripts/axes-register.py; T=$(mktemp -d); trap 'rm -rf "$T"' EXIT; fail=0
out() { python3 $S check 2>&1; }
# real tree: AXES.md is current (not stale) and the disk row is a measured win sourced from its TSV.
# Note: the register also reports FAIL lines for CPU.4.c / CONC.5 (closed nodes that still own losses);
# those are not disk-related and are not asserted here.
grep -q '^| disk | .*| win |.*docs/sprint/axes1d/disk.tsv' docs/sprint/AXES.md || { echo "FAIL: disk row not a measured win sourced from axes1d/disk.tsv"; fail=1; }
out | grep -q 'AXES.md is stale' && { echo "FAIL: AXES.md stale on real tree"; fail=1; }
# red helper: the mutant must print the expected FAIL text (exit status alone is not enough: the tree has other FAILs)
red() { if env "$@" python3 $S check 2>&1 | grep -q "$PAT"; then echo "ok red: $DESC"; else echo "FAIL: expected red ($PAT): $DESC"; fail=1; fi; }
grep -v '^p95-n1' docs/sprint/AXES-NODES.tsv > $T/n1.tsv
DESC="losing axis p95-n1 without node"; PAT='axis p95-n1 is LOSS with no node'; red AXES_NODES=$T/n1.tsv
sed 's/^p95-n1\tAXES.1.a.a/p95-n1\tNOPE.9/' docs/sprint/AXES-NODES.tsv > $T/n2.tsv
DESC="dead node id"; PAT='node NOPE.9 is not an open'; red AXES_NODES=$T/n2.tsv
sed 's/^pass-102\t-\t.*/pass-102\t-\ttoo short/' docs/sprint/AXES-NODES.tsv > $T/n3.tsv
DESC="short reason"; PAT='reason too short'; red AXES_NODES=$T/n3.tsv
awk -F'\t' 'BEGIN{OFS="\t"} NR>1&&$3=="pw-shared"{$14=$14*9} {print}' docs/sprint/conc2/layer1-grid.tsv > $T/g.tsv
DESC="doctored grid"; PAT='AXES.md is stale'; red AXES_GRID=$T/g.tsv
sed 's/^\(AXES.1.a.a\t[^\t]*\t[^\t]*\t[^\t]*\t[^\t]*\t\)TODO/\1DONE/' docs/sprint/GRAPH.tsv > $T/g2.tsv
DESC="owning node AXES.1.a.a closed (DONE)"; PAT='node AXES.1.a.a is not an open'; red AXES_GRAPH=$T/g2.tsv
DESC="disk TSV removed"; PAT='axis disk is unmeasured'; red AXES_DISK=$T/no-disk.tsv
sed 's/^\(disk\tchrome-pin-install\t[0-9]\t\)[0-9]*/\1999999999999/' docs/sprint/axes1d/disk.tsv > $T/d2.tsv
DESC="disk chrome bytes doctored"; PAT='AXES.md is stale'; red AXES_DISK=$T/d2.tsv
[ $fail = 0 ] && echo PASS
exit $fail
