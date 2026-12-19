import json,collections,csv
CV='145.0.7632.116'
cl=json.load(open('/tmp/fl-j2a-parse/classified.json'))
ORDER=['Ion (MIR/LIR/codegen named)','baseline/CacheIR','Ion+baseline (CacheIR-shared)','JIT-unspecified','wasm-JIT','regexp','GC','frontend','other-runtime','other-builtins']
JS=set(ORDER)
# full TSV: every CVE since 2020
with open('/home/patrickd/manuk/docs/sprint/fl/JS-POLICY-CVE.tsv','w',newline='') as f:
    w=csv.writer(f,delimiter='\t',lineterminator='\n')
    w.writerow(['chrome_ver','cve','first_mfsa','mfsas','class','basis','bugs','title'])
    for r in sorted(cl,key=lambda r:r['cve']):
        cls=r['tier'] if r['tier'] else 'UNCLASSIFIED'
        w.writerow([CV,r['cve'],r['mfsa'][0],' '.join(r['mfsa']),cls,r['basis'] or '',' '.join(map(str,r['bugs'])),r['title'].replace('\t',' ')])
cnt=collections.Counter(r['tier'] for r in cl if r['tier'] in JS)
print({k:cnt[k] for k in ORDER}, sum(cnt.values()))
# md js table
rows=[r for r in cl if r['tier'] in JS]
rows.sort(key=lambda r:(ORDER.index(r['tier']),r['cve']))
md=['| CVE | first MFSA | tier | basis | advisory title (component) |','|---|---|---|---|---|']
for r in rows:
    t=r['title'].split(' | ')[0].replace('|','/')
    md.append(f"| {r['cve']} | {r['mfsa'][0]} | {r['tier']} | {r['basis']} | {t} |")
open('/tmp/fl-j2a-parse/js_table.md','w').write('\n'.join(md)+'\n')
un=sum(1 for r in cl if r['tier'] is None or r['tier']=='UNLABELLED-memory-safety')
print('unlabelled',un)
