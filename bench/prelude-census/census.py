#!/usr/bin/env python3
"""FL.D1.1: which prelude constructs does ownjs reject?
python3 -I bench/prelude-census/census.py [--out DIR] [--drop NAME] [--drop-stub BLOCK] [--emit-realm FILE]
FL.D1.1.c: every prelude runs after host_stubs.js, so a failure is the engine's. A prelude that returns at its first
guard is `ownjs_bails`, not ok. Exits 1 if any failure is the host's (a missing stub) or cannot be classified, or extraction is broken.
Limit: an engine error a prelude catches itself (try/catch) is not seen.
Extracts the 16 event-loop preludes + the window prelude (+ the 2 dom_bindings preludes it runs beside) from the Rust
sources, feeds each whole to target/release/ownjs (real parse+compile+run), and counts lexical constructs ownjs lacks.
Exit 0 and writes census.tsv / constructs.tsv; exits 1 only if extraction is broken (a prelude missing/empty)."""
import re, subprocess, sys, os, collections, pathlib, json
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
def stubs(drop=None):
    """host_stubs.js plus a no-op for every `__name` native the Rust bindings register, less the dropped block"""
    text=(ROOT/"bench/prelude-census/host_stubs.js").read_text()
    natives=sorted({m for p in J.rglob("*.rs") for m in re.findall(r'c"(__[A-Za-z0-9_]+)"',p.read_text())})
    text+="//@natives\n"+"".join("function %s() {}\n"%n for n in natives)
    # doc_proto.js is installed first and every later prelude calls its `__defDoc`/`__thisDoc`
    text+="//@doc_proto\n"+extract(EL,"DOC_PROTO_JS")+"\n"
    # reflect.js reads the table the install step publishes just before it (a JSON string)
    text+="//@reflect_table\nglobalThis.__REFLECT_TABLE = %s;\n"%json.dumps(extract(J/"reflect_table.rs","REFLECT_TABLE"))
    blocks=re.split(r'(?m)^//@(\S+)\n',text); out=blocks[0]
    for name,body in zip(blocks[1::2],blocks[2::2]):
        if name!=drop: out+=body
    return out
# names the language (not the host) has to provide: a failure naming one of these is the engine's
ES=set("""Array ArrayBuffer BigInt Boolean DataView Date Error EvalError FinalizationRegistry Float32Array Float64Array
Function Int8Array Int16Array Int32Array Intl JSON Map Math Number Object Promise Proxy RangeError ReferenceError Reflect
RegExp Set String Symbol SyntaxError TypeError URIError Uint8Array Uint8ClampedArray Uint16Array Uint32Array WeakMap
WeakRef WeakSet WebAssembly decodeURI decodeURIComponent encodeURI encodeURIComponent escape eval globalThis isFinite
isNaN parseFloat parseInt unescape""".split())
def guard(src):
    """the condition of an early `if (...) { return; }` in the prelude's first lines, or None"""
    for l in [l for l in src.splitlines() if l.strip() and not l.strip().startswith("//")][:6]:
        m=re.match(r"\s*if \((.*)\)\s*\{\s*return;\s*\}",l)
        if m: return re.sub(r"(?<![\w$.])g\.","globalThis.",m.group(1))
def klass(msg):
    m=re.search(r"([\w$]+) is not defined",msg)
    if m: return "engine" if m.group(1) in ES else "host"
    # a parse error is certainly the engine's; a runtime TypeError may be a stub that is missing a method
    return "engine" if re.match(r"(SyntaxError|unexpected |expected |bad )",msg) else "unknown"
def main():
    a=sys.argv[1:]; out=pathlib.Path(a[a.index("--out")+1]) if "--out" in a else ROOT/"docs/sprint/fl/d1-1"
    drop=a[a.index("--drop")+1] if "--drop" in a else None
    drop_stub=a[a.index("--drop-stub")+1] if "--drop-stub" in a else None
    out.mkdir(parents=True,exist_ok=True)
    exe=ROOT/"target/release/ownjs"; tmp=out/"src"; tmp.mkdir(exist_ok=True)
    rows=[];tot=collections.Counter();bad=0
    (tmp/"_stubs.js").write_text(stubs(drop_stub))
    if "--emit-realm" in a:
        # one script for bench realm_bench: stubs (they already hold doc_proto and the reflect table) + every
        # prelude in install order; the last statement proves the whole script ran
        parts=[stubs(drop_stub)]+[extract(p,c) for n,p,c in PRE if n not in ("doc_proto.js","reflect_table.js")]
        pathlib.Path(a[a.index("--emit-realm")+1]).write_text("\n;\n".join(parts)+"\n;\n424242;\n")
    for name,path,const in PRE:
        src=extract(path,const)
        if not src or len(src)<20: print("FAIL extract",name); bad+=1; continue
        if drop==name: src=""
        # reflect_table is a JSON data blob (the engine hands it to JSON.parse), not a script: check it as an object literal
        (tmp/name).write_text("var __REFLECT_TABLE = "+src+";" if name=="reflect_table.js" else src)
        def run(file):
            r=subprocess.run([str(exe),"--pre",str(tmp/"_stubs.js"),str(file)],capture_output=True,text=True,timeout=60)
            msg=[l for l in (r.stdout+r.stderr).splitlines() if l.startswith(("ERROR","RESULT"))]
            return msg[0] if msg else f"rc{r.returncode}"
        line=run(tmp/name)
        verdict,res,cls="ownjs_ok","ok","-"
        if not line.startswith("RESULT"):
            res=line.split("\t",1)[-1]; verdict="ownjs_rejects"; cls=klass(res)
            if res.startswith("in --pre"): cls="host"
        elif (g:=guard(src)):
            (tmp/"_guard.js").write_text("!!(%s)"%g)
            if run(tmp/"_guard.js")!="RESULT\tfalse":
                # which clause fired: a language name means the engine lacks it, anything else is a missing stub
                for cl in g.split("||"):
                    (tmp/"_guard.js").write_text("!!(%s)"%cl)
                    if run(tmp/"_guard.js")!="RESULT\tfalse": break
                names=set(re.findall(r"typeof (?:globalThis\.)?([\w$]+)",cl))
                verdict,res,cls="ownjs_bails","returns at guard: "+cl.strip(),"engine" if names and names<=ES else "host"
        s=strip(src); c={k:len(re.findall(p,s,re.M)) for k,p in KINDS}
        tot.update(c)
        rows.append((name,len(src.splitlines()),len(src),verdict,res.replace("\t"," ")[:120],cls))
    with open(out/"census.tsv","w") as f:
        f.write("prelude\tlines\tbytes\tverdict\tfirst_error\terror_class\n")
        for r in rows: f.write("\t".join(map(str,r))+"\n")
    with open(out/"constructs.tsv","w") as f:
        f.write("construct\toccurrences\tchrome_ver\n")
        for k,v in sorted(tot.items(),key=lambda x:-x[1]): f.write(f"{k}\t{v}\t{os.environ.get('MANUK_CHROME_PIN','145.0.7632.116')}\n")
    ok=sum(r[3]=="ownjs_ok" for r in rows)
    host=sum(r[5] in ("host","unknown") for r in rows)
    print(f"{len(rows)} preludes ({sum(r[1] for r in rows)} lines): {ok} run on ownjs, {len(rows)-ok} do not ({host} for a host or unclassified reason)")
    for r in rows: print(f"  {r[0]:24s} {r[3]:14s} {r[5]:7s} {r[4]}")
    print("constructs (lexical count over all preludes):")
    for k,v in sorted(tot.items(),key=lambda x:-x[1]):
        if v: print(f"  {v:6d}  {k}")
    sys.exit(1 if bad or host else 0)
main()
