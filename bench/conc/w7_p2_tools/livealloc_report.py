import collections,subprocess,sys
agg=collections.defaultdict(int);cnt=collections.defaultdict(int)
for l in open('/tmp/live.txt'):
    if l.startswith('TOTAL'):print(l);continue
    f=l.split();agg[tuple(f[1:])]+=int(f[0]);cnt[tuple(f[1:])]+=1
top=sorted(agg.items(),key=lambda a:-a[1])[:int(sys.argv[1])]
for k,v in top:
    addrs=[x.split(':')[1] for x in k if x.startswith('manuk-mcp:')]
    out=subprocess.run(["addr2line","-C","-f","-e","/tmp/tgt-sym/release/manuk-mcp"]+addrs,capture_output=True,text=True).stdout.splitlines()[::2]
    print(v//1024,"KB",cnt[k],"allocs")
    skip=0
    for o in out:
        if any(w in o for w in("alloc::","core::ptr","raw_vec","RawVec","realloc","__rust","hashbrown","<alloc","Vec<","finish_grow","reserve")) and skip<3: skip+=0
        print("    ",o[:120])
