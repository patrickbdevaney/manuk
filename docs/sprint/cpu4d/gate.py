#!/usr/bin/env python3
"""CPU.4.d gate: gate.py <page> [max_cpu_s=0.04] [runs=3]. Spawns manuk-mcp --deterministic --backend engine, navigate, then
measures the process cpu-s (utime+stime from /proc/<pid>/stat, 10 ms ticks) spent across the `observe` call. Passes when the median
of the runs is <= max AND the observe text is byte-identical across runs (page ids normalised). chrome_ver=145.0.7632.116"""
import subprocess,sys,os,statistics
page=sys.argv[1];mx=float(sys.argv[2]) if len(sys.argv)>2 else 0.04;runs=int(sys.argv[3]) if len(sys.argv)>3 else 3
here=os.path.dirname(os.path.abspath(__file__));cpus=[];outs=[]
for i in range(runs):
    o=subprocess.run([sys.executable,f"{here}/one.py",page,f"/tmp/cpu4d-{page}-{i}.txt"],capture_output=True,text=True).stdout
    cpus.append(float([l for l in o.splitlines() if l.startswith("RES")][0].split()[3]))
    outs.append(open(f"/tmp/cpu4d-{page}-{i}.txt","rb").read())
med=statistics.median(cpus);same=len(set(outs))==1
print(f"{page}: observe cpu-s runs={cpus} median={med:.3f} max={mx} bytes={len(outs[0])} identical={same}")
sys.exit(0 if med<=mx and same else 1)
