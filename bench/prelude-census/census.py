#!/usr/bin/env python3
"""FL.D1.1: which prelude constructs does ownjs reject?  python3 -I bench/prelude-census/census.py [--out DIR] [--drop NAME]
Extracts the 16 event-loop preludes + the window prelude (+ the 2 dom_bindings preludes it runs beside) from the Rust
sources, feeds each whole to target/release/ownjs (real parse+compile+run), and counts lexical constructs ownjs lacks.
Exit 0 and writes census.tsv / constructs.tsv; exits 1 only if extraction is broken (a prelude missing/empty)."""
import re, subprocess, sys, os, collections, pathlib
ROOT = pathlib.Path(__file__).resolve().parents[2]
EL = ROOT/"engine/js/src/sm/event_loop.rs"; DB = ROOT/"engine/js/src/sm/dom_bindings.rs"
J = ROOT/"engine/js/src"
# (name, file, rust const / fn) in event_loop::install order
PRE = [("doc_proto.js",EL,"DOC_PROTO_JS"),("clock_skew.js",J/"determinism.rs","skew_prelude_js"),
 ("event_loop_prelude.js",EL,"PRELUDE"),("range.js",J/"range_js.rs","RANGE_JS"),("traversal.js",J/"traversal_js.rs","TRAVERSAL_JS"),
 ("collections.js",J/"collections_js.rs","COLLECTIONS_JS"),("attrs.js",J/"attrs_js.rs","ATTRS_JS"),
 ("reflect_table.js",J/"reflect_table.rs","REFLECT_TABLE"),("reflect.js",J/"reflect_js.rs","REFLECT_JS"),
 ("animatable.js",J/"animatable_js.rs","ANIMATABLE_JS"),("mutation.js",J/"mutation_js.rs","MUTATION_JS"),
 ("iframe.js",J/"iframe_js.rs","IFRAME_JS"),("document_url.js",J/"document_url_js.rs","DOCUMENT_URL_JS"),
 ("mse.js",J/"mse_js.rs","MSE_JS"),("xpath.js",J/"xpath_js.rs","XPATH_JS"),("inline_handlers.js",J/"inline_handlers_js.rs","INLINE_HANDLERS_JS"),
 ("window_prelude.js",DB,"WINDOW_PRELUDE"),("listener_prelude.js",DB,"LISTENER_PRELUDE"),("cssom_prelude.js",DB,"CSSOM_PRELUDE")]
def extract(path, name):
    s = path.read_text()
    m = re.search(r'(?:const %s: &str =|fn %s\(\) -> &\'static str \{)\s*r(#+)"' % (name, name), s)
    if not m: return None
    h = m.group(1); st = m.end(); en = s.index('"'+h, st)
    return s[st:en]
def strip(src):
    """drop comments and string/regex-ish literals (lexical, not a real tokenizer: documented limit)"""
    out=[];i=0;n=len(src)
    while i<n:
        c=src[i]
        if src.startswith("//",i):
            while i<n and src[i]!="\n": i+=1
        elif src.startswith("/*",i):
            j=src.find("*/",i+2); i=n if j<0 else j+2
        elif c in "\"'":
            j=i+1
            while j<n and src[j]!=c and src[j]!="\n":
                j+=2 if src[j]=="\\" else 1
            i=j+1; out.append('""')
        elif c=="`":
            j=i+1
            while j<n and src[j]!="`": j+=2 if src[j]=="\\" else 1
            out.append("`T`"); i=j+1
        else: out.append(c); i+=1
    return "".join(out)
KINDS = [("try/catch",r'\btry\s*\{'),("new",r'\bnew\s+[A-Za-z_$]'),("new.target",r'\bnew\.target'),("arrow function",r'=>'),
 ("let",r'\blet\b'),("const",r'\bconst\b'),("class",r'\bclass\b'),("template literal","`T`"),
 ("regex literal",r'(?:[=(,:;!&|?{}\[]|\breturn|^)\s*/(?![/*])(?:[^/\n\\]|\\.)+/[gimsuy]*'),
 ("for-in/of",r'\bfor\s*\([^;)]*\b(?:in|of)\b'),("in operator",r'\bin\b'),("instanceof",r'\binstanceof\b'),("delete",r'\bdelete\b'),
 ("switch",r'\bswitch\b'),("getter/setter",r'\b(?:get|set)\s+[A-Za-z_$][\w$]*\s*\('),("spread/rest",r'\.\.\.'),
 ("generator/async/await/yield",r'\b(?:async|await|yield)\b|function\s*\*'),("object method shorthand",r'[,{]\s*(?!\s)(?!(?:if|for|while|switch|catch|function|with|return)\b)[A-Za-z_$][\w$]*\s*\([^)]*\)\s*\{'),
 ("computed key / Symbol",r'\bSymbol\b|\[\s*Symbol'),("Proxy/Reflect",r'\b(?:Proxy|Reflect)\b'),("Promise",r'\bPromise\b'),
 ("Map/Set/WeakMap",r'\b(?:Map|Set|WeakMap|WeakSet)\b'),("JSON",r'\bJSON\b'),("Object.defineProperty",r'\bObject\.defineProperty\b'),
 ("with/label/debugger",r'\b(?:with|debugger)\b'),("comma-less trailing: ?.",r'\?\.'),("??",r'\?\?'),("**",r'\*\*')]
def main():
    a=sys.argv[1:]; out=pathlib.Path(a[a.index("--out")+1]) if "--out" in a else ROOT/"docs/sprint/fl/d1-1"
    drop=a[a.index("--drop")+1] if "--drop" in a else None
    out.mkdir(parents=True,exist_ok=True)
    exe=ROOT/"target/release/ownjs"; tmp=out/"src"; tmp.mkdir(exist_ok=True)
    rows=[];tot=collections.Counter();bad=0
    for name,path,const in PRE:
        src=extract(path,const)
        if not src or len(src)<20: print("FAIL extract",name); bad+=1; continue
        if drop==name: src=""
        # reflect_table is a JSON data blob (the engine hands it to JSON.parse), not a script: check it as an object literal
        (tmp/name).write_text("var __REFLECT_TABLE = "+src+";" if name=="reflect_table.js" else src)
        r=subprocess.run([str(exe),str(tmp/name)],capture_output=True,text=True,timeout=60)
        msg=[l for l in (r.stdout+r.stderr).splitlines() if l.startswith(("ERROR","RESULT"))]
        res=msg[0].split("\t",1)[1] if msg and msg[0].startswith("ERROR") else ("ok" if msg else f"rc{r.returncode}")
        s=strip(src); c={k:len(re.findall(p,s,re.M)) for k,p in KINDS}
        tot.update(c)
        rows.append((name,len(src.splitlines()),len(src),"ownjs_ok" if res=="ok" else "ownjs_rejects",res.replace("\t"," ")[:120]))
    with open(out/"census.tsv","w") as f:
        f.write("prelude\tlines\tbytes\tverdict\tfirst_error\n")
        for r in rows: f.write("\t".join(map(str,r))+"\n")
    with open(out/"constructs.tsv","w") as f:
        f.write("construct\toccurrences\tchrome_ver\n")
        for k,v in sorted(tot.items(),key=lambda x:-x[1]): f.write(f"{k}\t{v}\t{os.environ.get('MANUK_CHROME_PIN','145.0.7632.116')}\n")
    ok=sum(r[3]=="ownjs_ok" for r in rows)
    print(f"{len(rows)} preludes ({sum(r[1] for r in rows)} lines): {ok} run on ownjs, {len(rows)-ok} rejected")
    for r in rows: print(f"  {r[0]:24s} {r[3]:14s} {r[4]}")
    print("constructs (lexical count over all preludes):")
    for k,v in sorted(tot.items(),key=lambda x:-x[1]):
        if v: print(f"  {v:6d}  {k}")
    sys.exit(1 if bad else 0)
main()
