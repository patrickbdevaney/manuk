# USABLE.1.b.a.a.a.d.b: run `manuk render https://apnews.com/` N times under gdb (yama ptrace_scope=1 forbids attaching later);
# a run past STALL_S gets per-thread CPU over 5 s (<base>.cpu) and 3 all-thread backtraces (<base>.bt), then SIGKILL.
# usage: STALL_S=120 [TRAP_EVAL=1] [TRAP_PAINT=1: ev.js at render time just before paint] [TRAP_ARGS="--gui-path"] python3 scripts/stall-trap/trap.py N TAG   (outputs in target/d1b/)
# needs an unstripped target/release/manuk for named frames.
# Stall trap: run apnews --gui-path under gdb; if a run passes STALL_S, record per-thread CPU and
# 3 all-thread backtraces, then kill it.
import subprocess, sys, os, time, glob, signal
n=int(sys.argv[1]); tag=sys.argv[2]; STALL=int(os.environ.get("STALL_S","110"))
D="target/d1b"; os.makedirs(D,exist_ok=True)
ARGS=os.environ.get("TRAP_ARGS","--width 1280 --height 1024 --gui-path").split()
def threads(pid):
    r={}
    for t in glob.glob(f"/proc/{pid}/task/*"):
        try:
            s=open(t+"/stat").read(); comm=s[s.index("(")+1:s.rindex(")")]; f=s[s.rindex(")")+2:].split()
            r[t.split("/")[-1]]=(comm,f[0],int(f[11])+int(f[12]))
        except Exception: pass
    return r
for i in range(n):
    base=f"{D}/{tag}{i}"; png=base+".png"; trap=base+".bt"
    env={**os.environ,**({"MANUK_RENDER_EVAL":open("scripts/stall-trap/ev.js").read()} if os.environ.get("TRAP_EVAL") else {}),**({"MANUK_RENDER_EVAL_PAINT":open("scripts/stall-trap/ev.js").read()} if os.environ.get("TRAP_PAINT") else {}),"MANUK_RENDER_PHASES":"1","MANUK_NET_TRACE":os.path.abspath(base+".nt"),"MANUK_INCR_TRACE":"1","TRAP_OUT":trap}
    log=open(base+".log","w"); t0=time.time()
    g=subprocess.Popen(["gdb","-q","-nx","-batch","-x","scripts/stall-trap/gdbtrap.py","--args","./target/release/manuk","render","https://apnews.com/","-o",png]+ARGS,stdout=log,stderr=subprocess.STDOUT,env=env)
    pid=None; stalled=False
    while g.poll() is None:
        time.sleep(2)
        if pid is None:
            try: pid=int(subprocess.run(["pgrep","-P",str(g.pid),"manuk"],capture_output=True,text=True).stdout.split()[0])
            except Exception: pass
        if pid and time.time()-t0>STALL and not stalled:
            stalled=True
            a=threads(pid); time.sleep(5); b=threads(pid)
            with open(base+".cpu","w") as f:
                for tid,(c,st,cpu) in sorted(b.items(),key=lambda kv:-(kv[1][2]-a.get(kv[0],("","",kv[1][2]))[2])):
                    f.write(f"{tid} {c} {st} dcpu_ticks_5s={cpu-a.get(tid,('', '', cpu))[2]}\n")
            for k in range(3):
                os.kill(pid,signal.SIGWINCH); time.sleep(8)
            os.kill(pid,signal.SIGKILL)
    log.close(); w=time.time()-t0
    try:
        from PIL import Image
        im=Image.open(png).convert("RGB"); c=len(im.getcolors(1<<24) or [])
    except Exception: c=-1
    txt=open(base+".log",errors="replace").read()
    ch="Just a moment" in txt
    print(tag,i,f"wall={w:.0f}s","STALL" if stalled else "ok","colours",c,"challenge" if ch else "",flush=True)
