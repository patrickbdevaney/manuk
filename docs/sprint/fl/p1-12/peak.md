145.0.7632.116	run1	pss_anon_kb=48476	named_kb=48371	named/pss=0.998	G1=ok	tracked_usable_kb=43095	glibc_inuse_kb=43301	G2=ok	retained_kb=3741	glibc_free_kb=3635	G3=ok
145.0.7632.116	run2	pss_anon_kb=48848	named_kb=48711	named/pss=0.997	G1=ok	tracked_usable_kb=43102	glibc_inuse_kb=43314	G2=ok	retained_kb=3982	glibc_free_kb=3842	G3=ok
145.0.7632.116	run3	pss_anon_kb=48268	named_kb=48131	named/pss=0.997	G1=ok	tracked_usable_kb=43098	glibc_inuse_kb=43321	G2=ok	retained_kb=3726	glibc_free_kb=3631	G3=ok

chrome_ver=145.0.7632.116; 3 runs; MB, mean [min-max]
| holder | at peak | after load | transient (peak - after) |
|---|---|---|---|
| layout solve memo (per-node ComputedStyle copies) |  12.91 [12.87-12.93] |  12.91 [12.87-12.93] |   0.00 [0.00-0.00] |
| MCP session element maps |   6.61 [6.61-6.61] |   2.58 [2.58-2.58] |   4.04 [4.03-4.04] |
| SpiderMonkey objects/atoms/GC malloc data |   5.86 [5.86-5.86] |   6.46 [6.46-6.46] |  -0.60 [-0.60--0.60] |
| a11y tree (built per snapshot) |   4.16 [4.16-4.16] |   1.04 [1.04-1.04] |   3.12 [3.12-3.12] |
| malloc free/retained + chunk slack (remainder of malloc mappings) |   3.73 [3.64-3.89] |   6.59 [6.56-6.63] |  -2.86 [-2.99--2.67] |
| SpiderMonkey GC heap (mmap) |   3.36 [3.17-3.46] |   4.71 [4.64-4.75] |  -1.35 [-1.47--1.29] |
| DOM arena + text |   2.48 [2.47-2.48] |   2.49 [2.48-2.49] |  -0.01 [-0.01--0.01] |
| layout boxes |   2.04 [2.04-2.04] |   2.04 [2.04-2.04] |   0.00 [0.00-0.00] |
| computed styles (cascade) |   1.38 [1.38-1.38] |   1.38 [1.38-1.38] |   0.00 [0.00-0.00] |
| binary writable data (relocations, .data/.bss) |   1.16 [1.16-1.16] |   1.16 [1.16-1.16] |   0.00 [0.00-0.00] |
| SpiderMonkey parser/bytecode/source |   1.15 [1.14-1.15] |   1.16 [1.16-1.16] |  -0.01 [-0.01--0.01] |
| text shaping + fonts |   0.66 [0.66-0.66] |   0.66 [0.66-0.66] |   0.00 [0.00-0.00] |
| thread stacks |   0.46 [0.46-0.46] |   0.46 [0.46-0.46] |   0.00 [0.00-0.00] |
| network + async runtime |   0.40 [0.40-0.40] |   0.30 [0.30-0.30] |   0.10 [0.10-0.10] |
| HTML parser |   0.37 [0.37-0.37] |   0.37 [0.37-0.37] |   0.00 [0.00-0.00] |
| agent + MCP, other |   0.17 [0.17-0.18] |   0.15 [0.15-0.15] |   0.03 [0.03-0.03] |
| SpiderMonkey JIT code (mmap) |   0.13 [0.13-0.13] |   0.19 [0.19-0.19] |  -0.06 [-0.06--0.06] |
| shared libraries' writable data |   0.12 [0.12-0.12] |   0.12 [0.12-0.12] |   0.00 [0.00-0.00] |
| other anonymous (unnamed) |   0.11 [0.09-0.12] |   0.11 [0.09-0.12] |   0.00 [0.00-0.00] |
| SpiderMonkey JIT/IC |   0.05 [0.05-0.05] |   0.09 [0.09-0.09] |  -0.04 [-0.04--0.04] |
| stylesheets + selector index |   0.03 [0.03-0.03] |   0.03 [0.03-0.03] |   0.00 [0.00-0.00] |
| paint / display list |   0.03 [0.03-0.03] |   0.03 [0.03-0.03] |   0.00 [0.00-0.00] |
| JS bindings (DOM reflectors, realm setup) |   0.01 [0.01-0.01] |   0.01 [0.01-0.01] |  -0.00 [-0.00--0.00] |
| thread setup / libc / loader |   0.01 [0.01-0.01] |   0.01 [0.01-0.01] |   0.00 [0.00-0.00] |
| page state (manuk_page) |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |
| unnamed live heap |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |
| **Pss_Anon (smaps)** |  47.39 [47.14-47.70] |  45.05 [45.00-45.10] |   2.35 [2.10-2.61] |
PASS
