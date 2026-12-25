import sys,subprocess,collections
B,F,LOG=sys.argv[1:4]
t=[l for l in open(LOG) if l.startswith('TEXT')][-1].split(); lo,hi=int(t[1],16),int(t[2],16)
ph=subprocess.run(['readelf','-lW',B],capture_output=True,text=True).stdout
seg=[l.split() for l in ph.split('\n') if l.split()[:1]==['LOAD'] and 'E' in l.split()[6:8]][0]
foff,vaddr=int(seg[1],16),int(seg[2],16)
data=open(B,'rb').read()
def callret(a):
    o=a-lo+foff; x=data[o-6:o]
    return x[1]==0xE8 or (x[0]==0xFF and x[1]==0x15) or (x[4]==0xFF and (x[5]&0x38)==0x10) or (x[3]==0xFF and (x[4]&0x38)==0x10) or (x[1]==0xFF and (x[2]&0x38)==0x10)
rows=[]
for l in open(F):
    v=[int(x,16) for x in l.split()]
    if v: rows.append((v[0],[w for w in v[1:] if lo<=w<hi and callret(w)]))
need={r[0] for r in rows if lo<=r[0]<hi}|{w for r in rows for w in r[1]}
rel=sorted(need)
out=subprocess.run(['addr2line','-a','-f','-C','-i','-e',B]+[hex(a-lo+vaddr) for a in rel],capture_output=True,text=True).stdout.split('\n')
fr={};cur=None;i=0
while i<len(out)-1:
    if out[i].startswith('0x'): cur=int(out[i],16)-vaddr+lo; fr[cur]=[]; i+=1; continue
    fr[cur].append(out[i]); i+=2
fn=lambda a: fr.get(a,['?'])
tot=len(rows)
isclone=lambda a: any(('ComputedStyle' in f or 'ComputedValues' in f) and ('clone' in f or 'drop_in_place' in f) for f in fn(a))
sel=[r for r in rows if lo<=r[0]<hi and isclone(r[0])]
print(f'{F}: samples {tot}; leaf in ComputedStyle/Values clone|drop: {len(sel)} = {100*len(sel)/tot:.2f}%')
skip=() if len(sys.argv)>4 else ('core::','alloc::','<alloc','<core','std::','hashbrown','<hashbrown')
C=collections.Counter();D=collections.Counter()
for rip,st in sel:
    seen=[]
    for w in st:
        for f in fn(w):
            if f not in seen and not f.startswith(skip) and 'clone' not in f and 'drop_in_place' not in f: seen.append(f)
        if len(seen)>=4: break
    C[seen[0][:110] if seen else '(none)']+=1
    D[' <- '.join(x[:45] for x in seen[:3])]+=1
print('nearest caller:')
for k,v in C.most_common(12): print(f'  {100*v/len(sel):5.1f}% {k}')
print('chains:')
for k,v in D.most_common(8): print(f'  {100*v/len(sel):5.1f}% {k}')
print('distinct nearest callers',len(C))
print('sel with empty validated stack:',sum(1 for r in sel if not r[1]),'of',len(sel))
L=collections.Counter(fn(r[0])[0][:90] for r in sel); print('leaf fns:',L.most_common(4))
raw=[l.split() for l in open(F)]
print('median raw text-words per sample', sorted(len(x)-1 for x in raw)[len(raw)//2])
