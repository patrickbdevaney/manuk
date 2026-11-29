import sys,re,collections
def parse(pid):
    rows=[];cur=None
    for l in open(f"/proc/{pid}/smaps"):
        if re.match(r"^[0-9a-f]+-[0-9a-f]+ ",l):
            p=l.split(None,5); cur=dict(perm=p[1],name=(p[5].strip() if len(p)>5 else "[anon]"),pss=0,priv=0,shr=0,anon=0); rows.append(cur)
        else:
            k=l.split(":")[0]
            if k=="Pss":cur["pss"]=int(l.split()[1])
            elif k in("Private_Clean","Private_Dirty"):cur["priv"]+=int(l.split()[1])
            elif k=="Anonymous":cur["anon"]=int(l.split()[1])
    return rows
if __name__=="__main__":
    r=parse(sys.argv[1]);agg=collections.defaultdict(int)
    for x in r: agg[(x["name"].split("/")[-1] if x["name"].startswith("/") else x["name"], x["perm"])]+=x["pss"]
    for k,v in sorted(agg.items(),key=lambda a:-a[1])[:15]: print(v,k)
    print(sum(x["pss"] for x in r))
