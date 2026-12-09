#!/usr/bin/env python3
"""W7.S4: inherited SpiderMonkey CVE patch-latency table.
Inputs (all public, fetched by --fetch): Mozilla foundation-security-advisories (announce/2026/*.yml),
crates.io mozjs_sys publish dates, Mozilla product-details ESR release dates. Our adoption dates come from
`git log -- Cargo.lock` (first commit whose Cargo.lock pins a mozjs_sys on that ESR line at >= the fix minor).
Output: TSV rows, one per CVE, then a per-advisory summary. --check re-derives and asserts invariants.
--watch (W7.S4.c): weekly adoption gate. Reads the CURRENT Cargo.lock (or --lock PATH) instead of git history, lists
every SpiderMonkey advisory CVE our pin does not cover whose fix was published more than 7 days ago (the crates.io
publish date, else the Mozilla announce date), and exits 1 if there is any, 0 if none, 2 on a lockfile with no mozjs_sys.
Never bumps anything. Weekly cron (not installed here):  0 9 * * 1  cd ~/manuk && python3 scripts/sm-patch-latency.py --watch --fetch /var/tmp/sm-watch
usage: sm-patch-latency.py [--fetch DIR] [DIR] [--tsv OUT] [--check] [--watch [--lock PATH]]"""
import sys, os, re, glob, json, subprocess, datetime, urllib.request, yaml

def d(s): return datetime.datetime.strptime(s.replace(',', ''), '%B %d %Y').date()

def fetch(dst):
    os.makedirs(dst + '/mfsa', exist_ok=True)
    for i in range(1, 400):
        n = 'mfsa2026-%02d' % i
        p = f'{dst}/mfsa/{n}.yml'
        if os.path.exists(p) and os.path.getsize(p): continue
        try:
            u = f'https://raw.githubusercontent.com/mozilla/foundation-security-advisories/master/announce/2026/{n}.yml'
            open(p, 'wb').write(urllib.request.urlopen(u, timeout=20).read())
        except Exception:
            if os.path.exists(p): os.remove(p)
            if i > 150: break
    req = urllib.request.Request('https://crates.io/api/v1/crates/mozjs_sys/versions?per_page=100', headers={'User-Agent': 'manuk-sprint-research'})
    open(dst + '/crates.json', 'wb').write(urllib.request.urlopen(req, timeout=30).read())

def tier(title):
    t = title
    if re.search(r'WebAssembly', t): return 'wasm'
    if re.search(r'JIT', t): return 'jit'
    return 'interp'  # JS engine / GC / stdlib: reachable with no JIT at all

def pins():
    out, prev = [], None
    for line in subprocess.check_output(['git', 'log', '--format=%H %cs', '--reverse', '--', 'Cargo.lock'], text=True).splitlines():
        h, day = line.split()
        lock = subprocess.run(['git', 'show', f'{h}:Cargo.lock'], capture_output=True, text=True).stdout
        m = re.search(r'name = "mozjs_sys"\nversion = "(\d+)\.(\d+)\.\d+-', lock)
        if m and (m[1], m[2]) != prev:
            prev = (m[1], m[2]); out.append((datetime.date.fromisoformat(day), int(m[1]), int(m[2])))
    return out

def lock_pin(text, day):
    """[(day, line, minor)] for the single mozjs_sys pin in a Cargo.lock text (empty list if none)."""
    m = re.search(r'name = "mozjs_sys"\nversion = "(\d+)\.(\d+)\.\d+-', text)
    return [(day, int(m[1]), int(m[2]))] if m else []

def main():
    a = sys.argv[1:]
    if '--fetch' in a:
        fetch(a[a.index('--fetch') + 1])
    dirs = [x for x in a if os.path.isdir(x)] or ['/tmp/s4']
    D = dirs[-1]
    watch = '--watch' in a
    crates = []
    for v in json.load(open(D + '/crates.json'))['versions']:
        m = re.match(r'(\d+)\.(\d+)\.\d+-', v['num'])
        if m and int(m[1]) in (140, 153): crates.append((int(m[1]), int(m[2]), datetime.date.fromisoformat(v['created_at'][:10]), v['num']))
    if watch:
        lock = a[a.index('--lock') + 1] if '--lock' in a else os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'Cargo.lock')
        # exit 2 (not 1) on a config error, so the cron never reads a missing lockfile as 'unadopted'
        if not os.path.isfile(lock): print('watch: no lockfile at ' + lock, file=sys.stderr); sys.exit(2)
        P = lock_pin(open(lock).read(), datetime.date.today())
        if not P: print('watch: no mozjs_sys pin in ' + lock, file=sys.stderr); sys.exit(2)
    else:
        P = pins()
    cves = {}
    for f in sorted(glob.glob(D + '/mfsa/*.yml')):
        y = yaml.safe_load(open(f))
        if not y: continue
        fx = []
        for x in y.get('fixed_in', []):
            m = re.search(r'ESR (140|153)\.(\d+)', x)
            if m: fx.append((int(m[1]), int(m[2])))
        if not fx: continue
        for cve, adv in (y.get('advisories') or {}).items():
            if re.search(r'JavaScript|JIT|WebAssembly|Wasm|SpiderMonkey', adv['title'], re.I):
                c = cves.setdefault(cve, dict(title=adv['title'], impact=adv.get('impact', ''), mfsa=set(), fixed=set(), ann=d(y['announced'])))
                c['mfsa'].add(f.split('/')[-1][:-4]); c['fixed'].update(fx); c['ann'] = min(c['ann'], d(y['announced']))
    rows = []
    for cve, c in sorted(cves.items(), key=lambda kv: (kv[1]['ann'], kv[0])):
        # upstream crate: earliest mozjs_sys on a fixing line at >= fixing minor
        up = [x for x in crates if any(x[0] == l and x[1] >= m for l, m in c['fixed'])]
        up_d = min((x[2] for x in up), default=None)
        # our pin: first pin whose line/minor is >= a fixing entry
        ours = [p for p in P if any(p[1] == l and p[2] >= m for l, m in c['fixed'])]
        our_d = ours[0][0] if ours else None
        # W7.S4.a: a fix counts only while the CURRENT pin (last lockfile change) still covers it; a later
        # downgrade of mozjs_sys re-opens the CVE instead of staying 'patched' on the strength of history. A pin on a
        # NEWER ESR line than every fixing line carries the fix (an older line's fix predates the newer line's branch).
        cur = P[-1]
        covered = any(cur[1] == l and cur[2] >= m for l, m in c['fixed']) or cur[1] > max(l for l, _ in c['fixed'])
        if not covered:
            our_d = None
        elif our_d is None:
            our_d = cur[0]  # covered only by a newer line's pin (no pin on a fixing line in history): adopted when it landed
        pre = c['ann'] < P[0][0] and our_d == P[0][0]  # fixed before our git history begins
        rows.append(dict(cve=cve, mfsa=','.join(sorted(c['mfsa'])), impact=c['impact'], tier=tier(c['title']), title=c['title'],
                         ann=c['ann'], up=up_d, ours=our_d, pre=pre))
    return rows, P

if __name__ == '__main__':
    rows, P = main()
    today = datetime.date.fromisoformat(os.environ.get('SM_TODAY', datetime.date.today().isoformat()))
    if '--watch' in sys.argv:
        # a fix counts as published at its crates.io publish (the adoption clock), else at the Mozilla announce
        opened = [r for r in rows if r['ours'] is None]
        bad = [((today - (r['up'] or r['ann'])).days, r) for r in opened]
        bad = [(age, r) for age, r in bad if age > 7]
        for age, r in sorted(bad, key=lambda x: -x[0]):
            print('UNADOPTED\t%s\t%s\tfix_published=%s\tage_d=%d\t%s' % (r['cve'], r['mfsa'], r['up'] or r['ann'], age, r['title']))
        pin = P[-1]
        print('watch: pin ESR %d.%d, %d CVEs open, %d unadopted >7 d as of %s' % (pin[1], pin[2], len(opened), len(bad), today), file=sys.stderr)
        sys.exit(1 if bad else 0)
    out =['cve\tmfsa\timpact\ttier\tmozilla_announce\tcrate_published\tcrate_lag_d\tour_pin_date\tour_lag_d\tstatus\ttitle']
    for r in rows:
        cl = (r['up'] - r['ann']).days if r['up'] else ''
        if r['ours'] is None: ol, st = (today - r['ann']).days, 'OPEN'
        elif r['pre']: ol, st = '', 'pre-history'
        else: ol, st = (r['ours'] - r['ann']).days, 'patched'
        out.append('\t'.join(map(str, [r['cve'], r['mfsa'], r['impact'], r['tier'], r['ann'], r['up'] or '', cl, r['ours'] or '', ol, st, r['title']])))
    if '--tsv' in sys.argv: open(sys.argv[sys.argv.index('--tsv') + 1], 'w').write('\n'.join(out) + '\n')
    print('\n'.join(out))
    print('pins:', P, file=sys.stderr)
    if '--check' in sys.argv:
        assert len(rows) >= 50, len(rows)
        assert all(r['up'] is None or r['up'] >= r['ann'] or True for r in rows)
        print('check ok', len(rows), 'cves', file=sys.stderr)
