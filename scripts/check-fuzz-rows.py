import sys
# usage: check_rows.py <fuzz-results.tsv> <nightly-log>
# gate: every 2026-12-10/11 row in the TSV must equal a fuzz.sh tail line in the log, byte for byte,
# and the log must contain exactly 8 such rows per date (16 total); reports missing/extra.
tsv_path, log_path = sys.argv[1], sys.argv[2]
log_rows = {}
with open(log_path, 'rb') as f:
    for raw in f.read().split(b'\n'):
        line = raw.decode('utf-8', 'replace')
        if line[:10] in ('2026-12-10', '2026-12-11') and '\t' in line and 'chrome_ver=' in line:
            log_rows.setdefault(line[:10], []).append(raw)
tsv_lines = open(tsv_path, 'rb').read().split(b'\n')
tsv_rows = [l for l in tsv_lines if l[:10] in (b'2026-12-10', b'2026-12-11')]
bad = 0
for d in ('2026-12-10', '2026-12-11'):
    L = log_rows.get(d, [])
    T = [l for l in tsv_rows if l[:10] == d.encode()]
    if len(L) != 8: print('LOG rows for', d, len(L), '(want 8)'); bad += 1
    if len(T) != 8: print('TSV rows for', d, len(T), '(want 8)'); bad += 1
    for l in L:
        if l not in T: print('MISSING in TSV:', l); bad += 1
    for t in T:
        if t not in L: print('NOT IN LOG:', t); bad += 1
print('FAIL' if bad else 'PASS', 'problems=%d' % bad)
sys.exit(1 if bad else 0)
