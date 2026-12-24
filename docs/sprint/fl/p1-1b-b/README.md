# FL.P1.1.b.b: A2 A/B rerun on a quiet host

Command (three invocations, each gated on `/proc/pressure/cpu` some avg60 < 1 read right before the run):
`MANUK_CHROME_PIN=145.0.7632.116 python3 -I bench/conc/fl_p1_1_b_ab.py 3 200 --page=eager`

| pass | spare on p50 ms [min-max] | spare off p50 ms [min-max] | digest equal | gate |
|---|---|---|---|---|
| run1.tsv | 4.29 [4.21-4.81] | 12.78 [12.69-13.68] | True | PASS |
| run2.tsv | 3.98 [3.90-4.18] | 12.43 [12.03-12.78] | True | PASS |
| run3.tsv | 4.05 [4.02-4.10] | 12.42 [12.42-12.45] | True | PASS |

Bands disjoint in all three passes; on p50 <= 8.2 ms in all three.

Mutant (red proof): `fl_p1_1_b_ab.py 1 200 --page=eager --mutate=nospare` (spare forced off in the on arm):
on p50 12.72, off p50 12.75, gate FAIL, exit 1 (mutant-nospare.tsv).

Load note: the first FL.P1.1.b attempt (p50 10.7 ms) ran while another job held 5 cores; the
passes above were run only with cpu avg60 < 1 (read 0.17-0.94 at start; post-run readings were higher, from other jobs).
