#!/usr/bin/env python3
"""FL.J2.a.a: tier the 'Memory safety bugs fixed in ...' rollup CVEs by the Bugzilla component of the
bugs the MFSA page links for each CVE (the earlier pass missed the per-CVE buglist links).
Inputs: pages dir of mfsa*.html (arg1), bz.json of {id:{component,summary}} from the Bugzilla REST
API (arg2). Rewrites the UNLABELLED rows of docs/sprint/fl/JS-POLICY-CVE.tsv and the JS table in JS-POLICY.md.
A rollup CVE covers several bugs; its tier is the tier of its MOST PERSISTENT visible JS bug (the one
hardest to remove by turning JIT tiers off), so no 'removed by baseline/none' number is inflated."""
import re,glob,json,csv,sys
TSV='docs/sprint/fl/JS-POLICY-CVE.tsv'; MD='docs/sprint/fl/JS-POLICY.md'
pages,bzf=sys.argv[1],sys.argv[2]
bz={int(k):v for k,v in json.load(open(bzf)).items()}
rows=list(csv.DictReader(open(TSV,encoding='utf-8'),delimiter='\t'))
want={r['cve'] for r in rows if r['class']=='UNLABELLED-memory-safety'}
cb={c:set() for c in want}
for f in glob.glob(pages+'/*.html'):
    t=open(f,errors='replace').read()
    for m in re.finditer(r'<h4 id="(CVE-\d{4}-\d+)"',t):
        if m.group(1) in want:
            seg=t[m.end():t.find('</section>',m.end())]
            for b in re.findall(r'bugzilla\.mozilla\.org/[^"]*?(?:id=|bug_id=)([0-9%2C]+)',seg):
                cb[m.group(1)].update(int(x) for x in re.findall(r'\d{6,8}',b.replace('%2C',',')))
PERSIST=['other-runtime','GC','frontend','other-builtins','baseline/CacheIR','Ion+baseline (CacheIR-shared)','JIT-unspecified','regexp','Ion (MIR/LIR/codegen named)','wasm-JIT']
def tier(b):
    c,s=b['component'],b.get('summary','')
    if c=='JavaScript: WebAssembly': return 'wasm-JIT'
    if c=='JavaScript: GC': return 'GC'
    if c in('JavaScript: Standard Library','JavaScript: Internationalization API'): return 'other-builtins'
    if c=='JavaScript: Debugger API': return 'other-runtime'
    if c=='JavaScript Engine: JIT':
        ion=re.search(r'\bM[A-Z][a-z]+[A-Z][A-Za-z]*\b|\bL[A-Z][a-z]+[A-Z][A-Za-z]*\b|IonAnalysis|IonBuilder|CodeGenerator|ionScript|\bIon\b|\bMIR\b|\bLIR\b|\bWarp',s)
        base=re.search(r'baseline|cacheir|\bIC\b|inline cache|ICStub|BaselineIC',s,re.I)
        return ('Ion (MIR/LIR/codegen named)' if ion and not base else 'baseline/CacheIR' if base and not ion
                else 'Ion+baseline (CacheIR-shared)' if base and ion else 'JIT-unspecified')
    if c=='JavaScript Engine':
        if re.search(r'parser|parsing|frontend|front-end|bytecode|emitter|syntax|scanner|tokeni[sz]|\bAST\b',s,re.I): return 'frontend'
        if re.search(r'regexp|regex',s,re.I): return 'regexp'
        if re.search(r'garbage|during GC|\bGC\b|incremental',s): return 'GC'
        return 'other-runtime'
    return None
for r in rows:
    if r['class']!='UNLABELLED-memory-safety': continue
    bs=sorted(cb[r['cve']]); vis=[b for b in bs if b in bz]; r['bugs']=' '.join(map(str,bs))
    tiers=[tier(bz[b]) for b in vis]; tiers=[t for t in tiers if t]
    if tiers:
        r['class']=min(tiers,key=PERSIST.index); r['basis']=f'rollup-bug-component ({len(tiers)} JS of {len(bs)} bugs, {len(vis)} visible)'
    elif bs and len(vis)==len(bs):
        r['class']='excluded-other-component'; r['basis']=f'rollup-bug-component (all {len(bs)} bugs visible, none JavaScript)'
    else:
        why=('MFSA page links no bug' if not bs else f'{len(bs)-len(vis)} of {len(bs)} linked bugs security-restricted (anonymous Bugzilla REST returns none), the {len(vis)} visible are not JavaScript')
        r['basis']=f'no component label; {why}; Red Hat hydra + Debian tracker carry only the rollup text, no component'
w=csv.DictWriter(open(TSV,'w',newline='',encoding='utf-8'),fieldnames=list(rows[0]),delimiter='\t',lineterminator='\n'); w.writeheader(); w.writerows(rows)
ORDER=['Ion (MIR/LIR/codegen named)','wasm-JIT','regexp','JIT-unspecified','baseline/CacheIR','Ion+baseline (CacheIR-shared)','GC','frontend','other-runtime','other-builtins']
js=[r for r in rows if r['class'] in ORDER]; js.sort(key=lambda r:(ORDER.index(r['class']),r['cve']))
md=open(MD,encoding='utf-8').read().split('\n')
i=next(k for k,l in enumerate(md) if l.startswith('| CVE | first MFSA | tier'))
j=i+2
while md[j].startswith('| CVE-'): j+=1
tbl=[f"| {r['cve']} | {r['first_mfsa']} | {r['class']} | {r['basis']} | {r['title'].split(' | ')[0].replace('|','/')} |" for r in js]
md[i+2:j]=tbl; open(MD,'w',encoding='utf-8').write('\n'.join(md))
import collections; print(len(rows),len(js),collections.Counter(r['class'] for r in js),collections.Counter(r['class'] for r in rows if r['class'].startswith(('UNL','excl'))))
