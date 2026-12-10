#!/usr/bin/env python3
"""CPU.4.e: phase shares (phase cpu-s / wait4 total, per page, median over rounds) side by side:
loaded-host CPU.4 run (docs/sprint/cpu4) vs quiet-host remeasure (docs/sprint/cpu4e, same tree). Prints a markdown table
and the largest absolute share shift per page; a share moves 'within 5 points' when |quiet-loaded| <= 5 percentage points.
shares.py   (no args; paths are relative to this file)"""
import os,sys,statistics as st,collections
here=os.path.dirname(os.path.abspath(__file__));base=os.path.join(here,"..")
PAGES=["mdn-css","w3c","rfc-editor"]
def med(path):
    d=collections.defaultdict(list)
    for l in open(path):
        r,pg,k,v=l.rstrip("\n").split("\t")[:4];d[(pg,k)].append(float(v))
    return {k:st.median(v) for k,v in d.items()}
def phases(dirpath,arm):
    D=med(os.path.join(dirpath,f"phases-{arm}.tsv"));out={}
    for pg in PAGES:
        tot=D[(pg,"TOTAL_rusage")]
        out[pg]={k[1]:v/tot*100 for k,v in D.items() if k[0]==pg and not k[1].startswith("  ") and k[1] not in("TOTAL_rusage","SUM_attributed")}
        out[pg]["_total"]=tot
    return out
def totals(dirpath):
    T=collections.defaultdict(list)
    for l in open(os.path.join(dirpath,"totals.tsv")):
        r,pg,a,c=l.split("\t")[:4];T[(pg,a)].append(float(c))
    return {k:st.median(v) for k,v in T.items()}
loaded=os.path.join(base,"cpu4");quiet=os.path.join(here)
worst={}
for arm in("mcp","dump"):
    L=phases(loaded,arm);Q=phases(quiet,arm)
    print(f"\n### {arm}: phase share of the wait4 total (%), loaded CPU.4 vs quiet remeasure\n")
    print("| phase | "+" | ".join(f"{p} loaded | {p} quiet | Δ pts" for p in PAGES)+" |")
    print("|---|"+"---|"*(3*len(PAGES)))
    keys=[k for k in L[PAGES[0]] if k!="_total"]
    for k in keys:
        cells=[]
        for p in PAGES:
            a=L[p].get(k,0.0);b=Q[p].get(k,0.0);cells+= [f"{a:.1f}",f"{b:.1f}",f"{b-a:+.1f}"]
            if abs(b-a)>worst.get((arm,p),(-1,""))[0]:worst[(arm,p)]=(abs(b-a),k)
        print(f"| {k} | "+" | ".join(cells)+" |")
    print("| **total cpu-s** | "+" | ".join(f"{L[p]['_total']:.3f} | {Q[p]['_total']:.3f} | " for p in PAGES)+" |")
TL=totals(loaded);TQ=totals(quiet)
print("\n### totals (median cpu-s, all rounds ok), loaded CPU.4 vs quiet remeasure\n")
print("| arm | "+" | ".join(f"{p} loaded | {p} quiet" for p in PAGES)+" |")
print("|---|"+"---|"*(2*len(PAGES)))
for a in("manuk-mcp","a11y-dump","chrome"):
    print(f"| {a} | "+" | ".join(f"{TL[(p,a)]:.3f} | {TQ[(p,a)]:.3f}" for p in PAGES)+" |")
print("\nlargest |Δ| share per page:")
for (arm,p),(v,k) in sorted(worst.items()):
    print(f"- {arm} {p}: {v:.1f} pts ({k})")
