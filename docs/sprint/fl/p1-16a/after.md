145.0.7632.116	run1	pss_anon_kb=29276	named_kb=29171	named/pss=0.996	G1=ok	tracked_usable_kb=23159	glibc_inuse_kb=23435	G2=ok	retained_kb=3077	glibc_free_kb=2949	G3=ok
145.0.7632.116	run2	pss_anon_kb=29372	named_kb=29235	named/pss=0.995	G1=ok	tracked_usable_kb=23155	glibc_inuse_kb=23385	G2=ok	retained_kb=3093	glibc_free_kb=3003	G3=ok
145.0.7632.116	run3	pss_anon_kb=29588	named_kb=29483	named/pss=0.996	G1=ok	tracked_usable_kb=23166	glibc_inuse_kb=23422	G2=ok	retained_kb=3390	glibc_free_kb=3274	G3=ok

chrome_ver=145.0.7632.116; 3 runs; MB, mean [min-max]
| holder | at peak | after load | transient (peak - after) |
|---|---|---|---|
| SpiderMonkey objects/atoms/GC malloc data |   6.10 [6.08-6.12] |   6.10 [6.08-6.12] |   0.00 [0.00-0.00] |
| SpiderMonkey GC heap (mmap) |   4.13 [4.11-4.14] |   4.13 [4.11-4.14] |   0.00 [0.00-0.00] |
| malloc free/retained + chunk slack (remainder of malloc mappings) |   3.11 [3.01-3.31] |   4.66 [4.54-4.89] |  -1.55 [-1.57--1.52] |
| DOM arena + text |   3.04 [3.04-3.04] |   2.49 [2.49-2.49] |   0.55 [0.55-0.55] |
| MCP session element maps |   2.23 [2.23-2.23] |   2.00 [2.00-2.01] |   0.23 [0.22-0.23] |
| a11y tree (built per snapshot) |   2.14 [2.13-2.14] |   1.05 [1.05-1.05] |   1.09 [1.08-1.10] |
| layout boxes |   1.40 [1.40-1.40] |   1.40 [1.40-1.40] |   0.00 [0.00-0.00] |
| computed styles (cascade) |   1.38 [1.38-1.38] |   1.38 [1.38-1.38] |   0.00 [0.00-0.00] |
| binary writable data (relocations, .data/.bss) |   1.16 [1.16-1.16] |   1.16 [1.16-1.16] |   0.00 [0.00-0.00] |
| text shaping + fonts |   1.15 [1.15-1.15] |   1.15 [1.15-1.15] |   0.00 [0.00-0.00] |
| SpiderMonkey parser/bytecode/source |   0.75 [0.74-0.76] |   0.75 [0.74-0.76] |   0.00 [0.00-0.00] |
| thread stacks |   0.47 [0.46-0.47] |   0.47 [0.47-0.47] |  -0.00 [-0.00--0.00] |
| HTML parser |   0.37 [0.37-0.37] |   0.37 [0.37-0.37] |   0.00 [0.00-0.00] |
| agent + MCP, other |   0.29 [0.29-0.29] |   0.24 [0.24-0.24] |   0.05 [0.05-0.05] |
| layout solve memo (per-node ComputedStyle copies) |   0.28 [0.28-0.28] |   0.28 [0.28-0.28] |   0.00 [0.00-0.00] |
| SpiderMonkey JIT code (mmap) |   0.18 [0.18-0.18] |   0.18 [0.18-0.18] |   0.00 [0.00-0.00] |
| network + async runtime |   0.15 [0.14-0.15] |   0.15 [0.14-0.15] |  -0.00 [-0.00--0.00] |
| shared libraries' writable data |   0.12 [0.12-0.12] |   0.12 [0.12-0.12] |   0.00 [0.00-0.00] |
| other anonymous (unnamed) |   0.10 [0.09-0.12] |   0.10 [0.09-0.12] |   0.00 [0.00-0.00] |
| SpiderMonkey JIT/IC |   0.09 [0.09-0.09] |   0.09 [0.09-0.09] |   0.00 [0.00-0.00] |
| stylesheets + selector index |   0.03 [0.03-0.03] |   0.03 [0.03-0.03] |   0.00 [0.00-0.00] |
| paint / display list |   0.03 [0.03-0.03] |   0.03 [0.03-0.03] |   0.00 [0.00-0.00] |
| JS bindings (DOM reflectors, realm setup) |   0.01 [0.01-0.01] |   0.01 [0.01-0.01] |   0.00 [0.00-0.00] |
| thread setup / libc / loader |   0.01 [0.01-0.01] |   0.01 [0.01-0.01] |   0.00 [0.00-0.00] |
| page state (manuk_page) |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |
| unnamed live heap |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |
| **Pss_Anon (smaps)** |  28.72 [28.59-28.89] |  28.35 [28.21-28.55] |   0.37 [0.34-0.38] |
PASS
