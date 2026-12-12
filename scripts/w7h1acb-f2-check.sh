#!/bin/bash
# W7.H1.a.a.c.b gate: docs/sprint/w7/F2-ratio-20.txt must hold exactly 20 consecutive bench rows.
# Recomputes (awk) row count, median/max of large/mid ratio, and count above the F2 floor (7.5).
# Exit 1 if the row count is not 20, a stored ratio does not match large/mid, or a row is malformed.
# Measurement only: it reports the distribution and never edits a threshold.
set -u
F="${1:-docs/sprint/w7/F2-ratio-20.txt}"
FLOOR=7.5
awk -F'\t' -v floor="$FLOOR" '
  /^#/ || $1 == "run" { next }
  NF != 6 { print "MALFORMED row " NR ": " $0; bad=1; next }
  {
    n++; l=$2+0; m=$3+0; r=$4+0
    if (m <= 0) { print "MALFORMED zero mid at row " $1; bad=1; next }
    if ((l/m - r)^2 > 0.0001) { print "RATIO MISMATCH run " $1 ": stored " r " vs recomputed " sprintf("%.4f", l/m); bad=1 }
    rat[n] = l/m
    if (rat[n] > mx || n == 1) mx = rat[n]
    if (rat[n] > floor) over++
  }
  END {
    if (n != 20) { print "ROW COUNT " n " != 20"; bad=1 }
    # insertion sort for median
    for (i=1;i<=n;i++) for (j=i+1;j<=n;j++) if (rat[j] < rat[i]) { t=rat[i]; rat[i]=rat[j]; rat[j]=t }
    med = (n % 2) ? rat[(n+1)/2] : (rat[n/2] + rat[n/2+1]) / 2
    printf "rows=%d median=%.3fx max=%.3fx min=%.3fx above_%.1fx=%d\n", n, med, mx, rat[1], floor, over+0
    exit bad
  }
' "$F"
