145.0.7632.116	run1	pss_anon_kb=48908	named_kb=48803	named/pss=0.998	G1=ok	tracked_usable_kb=43104	glibc_inuse_kb=43318	G2=ok	retained_kb=4092	glibc_free_kb=3958	G3=ok
145.0.7632.116	run2	pss_anon_kb=48888	named_kb=48783	named/pss=0.998	G1=ok	tracked_usable_kb=43109	glibc_inuse_kb=43331	G2=ok	retained_kb=4107	glibc_free_kb=3953	G3=ok
145.0.7632.116	run3	pss_anon_kb=48576	named_kb=48471	named/pss=0.998	G1=ok	tracked_usable_kb=43106	glibc_inuse_kb=43326	G2=ok	retained_kb=4082	glibc_free_kb=3966	G3=ok

chrome_ver=145.0.7632.116; 3 runs; MB, mean [min-max]
| holder | at peak | after load | transient (peak - after) |
|---|---|---|---|
| layout solve memo (per-node ComputedStyle copies) |  12.91 [12.87-12.93] |  12.91 [12.87-12.93] |   0.00 [0.00-0.00] |
| MCP session element maps |   6.61 [6.61-6.62] |   2.58 [2.58-2.58] |   4.04 [4.04-4.04] |
| SpiderMonkey objects/atoms/GC malloc data |   5.86 [5.85-5.86] |   6.46 [6.45-6.46] |  -0.60 [-0.60--0.60] |
| a11y tree (built per snapshot) |   4.16 [4.16-4.16] |   1.04 [1.04-1.04] |   3.12 [3.12-3.12] |
| malloc free/retained + chunk slack (remainder of malloc mappings) |   4.00 [3.99-4.01] |   6.69 [6.66-6.73] |  -2.69 [-2.73--2.66] |
| SpiderMonkey GC heap (mmap) |   3.36 [3.20-3.46] |   4.70 [4.65-4.74] |  -1.34 [-1.45--1.28] |
| DOM arena + text |   2.48 [2.48-2.48] |   2.49 [2.48-2.49] |  -0.01 [-0.01--0.01] |
| layout boxes |   2.04 [2.04-2.04] |   2.04 [2.04-2.04] |   0.00 [0.00-0.00] |
| computed styles (cascade) |   1.38 [1.38-1.38] |   1.38 [1.38-1.38] |   0.00 [0.00-0.00] |
| binary writable data (relocations, .data/.bss) |   1.16 [1.16-1.16] |   1.16 [1.16-1.16] |   0.00 [0.00-0.00] |
| SpiderMonkey parser/bytecode/source |   1.15 [1.14-1.15] |   1.16 [1.16-1.16] |  -0.01 [-0.01--0.01] |
| text shaping + fonts |   0.66 [0.66-0.66] |   0.66 [0.66-0.66] |   0.00 [0.00-0.00] |
| thread stacks |   0.46 [0.46-0.46] |   0.46 [0.46-0.46] |   0.00 [0.00-0.00] |
| network + async runtime |   0.40 [0.40-0.40] |   0.30 [0.30-0.31] |   0.10 [0.10-0.10] |
| HTML parser |   0.37 [0.37-0.37] |   0.37 [0.37-0.37] |   0.00 [0.00-0.00] |
| agent + MCP, other |   0.17 [0.17-0.17] |   0.15 [0.15-0.15] |   0.03 [0.03-0.03] |
| SpiderMonkey JIT code (mmap) |   0.13 [0.13-0.13] |   0.19 [0.19-0.19] |  -0.06 [-0.06--0.06] |
| shared libraries' writable data |   0.12 [0.12-0.12] |   0.12 [0.12-0.12] |   0.00 [0.00-0.00] |
| other anonymous (unnamed) |   0.09 [0.09-0.09] |   0.09 [0.09-0.09] |   0.00 [0.00-0.00] |
| SpiderMonkey JIT/IC |   0.05 [0.05-0.05] |   0.09 [0.09-0.09] |  -0.04 [-0.04--0.04] |
| stylesheets + selector index |   0.03 [0.03-0.03] |   0.03 [0.03-0.03] |   0.00 [0.00-0.00] |
| paint / display list |   0.03 [0.03-0.03] |   0.03 [0.03-0.03] |   0.00 [0.00-0.00] |
| JS bindings (DOM reflectors, realm setup) |   0.01 [0.01-0.01] |   0.01 [0.01-0.01] |  -0.00 [-0.00--0.00] |
| thread setup / libc / loader |   0.01 [0.01-0.01] |   0.01 [0.01-0.01] |   0.00 [0.00-0.00] |
| page state (manuk_page) |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |
| unnamed live heap |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |
| **Pss_Anon (smaps)** |  47.65 [47.44-47.76] |  45.12 [45.00-45.22] |   2.53 [2.44-2.61] |
PASS
