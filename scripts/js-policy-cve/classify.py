import json,re,collections,sys
rows=json.load(open('/tmp/fl-j2a-parse/cves.json'))
bugs={int(k):v for k,v in json.load(open('/tmp/fl-j2a-bz/bugs.json')).items()}
cve_bugs=json.load(open('/tmp/fl-j2a-parse/cve_bugs.json'))
by=collections.OrderedDict()
for r in rows:
    d=by.setdefault(r['cve'],{'cve':r['cve'],'mfsa':set(),'titles':[],'bugs':set(),'impact':r['impact']})
    d['mfsa'].add(r['mfsa']); d['titles'].append(r['title'])
for c,d in by.items():
    d['bugs']=set(cve_bugs.get(c,[]))
    d['mfsa']=sorted(d['mfsa'])
def year(d): return min(int(m[:4]) for m in d['mfsa'])
since=[d for d in by.values() if year(d)>=2020]

LABEL=[ (r'JavaScript: WebAssembly component','wasm'),
        (r'JavaScript: GC component','GC'),
        (r'JavaScript Engine: JIT component','JIT'),
        (r'JavaScript Engine component','JSENG'),
        (r'JavaScript: Standard Library component','JSLIB'),
        (r'JavaScript: Internationalization','JSLIB') ]
TITLE_JS=[ # NOMATCH titles that are engine-internal (no component label)
  (r'garbage|during GC|\bGC\b|incremental','GC'),
  (r'JavaScript (Realm|object|Strings|code|state machine|Type confusion|engine|NativeTypes|variables)|JavaScript engine|JavaScript Type|JavaScript switch|JavaScript Text|JavaScript JSON|JavaScript object|JavaScript code|NativeTypes|generators|Wild pointer dereference in JavaScript|JavaScript Strings|Invalid free from JavaScript|Use-after-free in JavaScript|Compartment mismatch when parsing JavaScript|JavaScript Execution via|Memory corruption when using JavaScript','JSENG'),
]
NOT_ENGINE=r'PDF\.js|Reader View|JavaScript URI|JavaScript dialogs|JavaScript Dialogs|JavaScript alerts|JavaScript unexpectedly|JavaScript links|JavaScript injection|JavaScript execution via|JavaScript execution in|Privileged JavaScript|Copy as cURL|template tag|XSL|QR code|IMAP|Spoofed PDF|JavaScript Execution via Spoofed'
JIT_ION=r'\bion\b|ionmonkey|\bwarp\b|\bMIR\b|\bLIR\b|\bIonBuilder|\bion-'
JIT_BASE=r'baseline|cacheir|\bIC\b|inline cache|\bstub|jit-?stub'
FRONT=r'parser|parsing|frontend|front-end|bytecode|emitter|syntax|scanner|tokeni[sz]|BytecodeEmitter|\bAST\b'
REGEXP=r'regexp|regex'
def bug_text(d):
    out=[]
    for b in d['bugs']:
        if b in bugs: out.append(bugs[b])
    return out

def classify(d):
    t=' | '.join(d['titles'])
    labs=[]
    for pat,cl in LABEL:
        if re.search(pat,t): labs.append(cl)
    basis='title-label'
    summ=' '.join(b.get('summary','') for b in bug_text(d))
    bcomp=' '.join(b.get('component','') for b in bug_text(d))
    if not labs:
        # bug component if visible
        if re.search(r'JavaScript',bcomp):
            m=re.search(r'JavaScript: WebAssembly',bcomp)
            if m: labs=['wasm']
            elif 'JavaScript: GC' in bcomp: labs=['GC']
            elif 'JavaScript Engine: JIT' in bcomp: labs=['JIT']
            elif 'JavaScript Engine' in bcomp: labs=['JSENG']
            elif 'JavaScript: Standard' in bcomp: labs=['JSLIB']
            basis='bug-component'
    if not labs:
        for pat,cl in TITLE_JS:
            if re.search(pat,t) and not re.search(NOT_ENGINE,t):
                labs=[cl]; basis='title-keyword'; break
    if not labs:
        if re.search(NOT_ENGINE,t) or re.search(r'JavaScript',t):
            return 'excluded-not-engine', basis, t
        if re.search(r' component\s*$| component in ',t) or (bcomp and not re.search(r'JavaScript',bcomp)):
            return 'excluded-other-component', basis, t
        return 'UNLABELLED-memory-safety', 'no component label, no visible JS bug', t
    lab=labs[0]
    if lab=='JIT':
        text=summ+' '+t
        ion_mir=re.search(r'\bM[A-Z][a-z]+[A-Z][A-Za-z]*\b|\bL[A-Z][a-z]+[A-Z][A-Za-z]*\b|IonAnalysis|IonBuilder|CodeGenerator|ionScript|\bIon\b|\bMIR\b|\bLIR\b|\bWarp',text)
        base=re.search(r'baseline|cacheir|\bIC\b|inline cache|ICStub|BaselineIC',text,re.I)
        if ion_mir and not base: tier='Ion (MIR/LIR/codegen named)'
        elif base and not ion_mir: tier='baseline/CacheIR'
        elif base and ion_mir: tier='Ion+baseline (CacheIR-shared)'
        else: tier='JIT-unspecified'
        return tier, basis if basis!='title-label' else 'title-label+'+('bug-summary' if summ else 'no-bug-text'), t
    if lab=='wasm': return 'wasm-JIT', basis, t
    if lab=='GC': return 'GC', basis, t
    if lab=='JSLIB': return 'other-builtins', basis, t
    if lab=='JSENG':
        text=summ+' '+t
        if re.search(FRONT,text,re.I): return 'frontend', basis, t
        if re.search(REGEXP,text,re.I): return 'regexp', basis, t
        if re.search(r'\bGC\b|garbage',text): return 'GC', basis, t
        return 'other-runtime', basis, t
    return None,None,t

res=[]
for d in since:
    tier,basis,t=classify(d)
    res.append((d,tier,basis,t))
json.dump([{'cve':d['cve'],'mfsa':d['mfsa'],'tier':tier,'basis':basis,'title':t,'bugs':sorted(d['bugs'])} for d,tier,basis,t in res],open('/tmp/fl-j2a-parse/classified.json','w'),indent=0)
cnt=collections.Counter(tier if tier else 'UNCLASSIFIABLE' for d,tier,basis,t in res)
print('CVEs since 2020 (advisory year>=2020):',len(since))
for k,v in cnt.most_common(): print(f'{v:5d} {k}')
