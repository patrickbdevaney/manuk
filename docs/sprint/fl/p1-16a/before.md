145.0.7632.116	run1	pss_anon_kb=30456	named_kb=30319	named/pss=0.996	G1=ok	tracked_usable_kb=23661	glibc_inuse_kb=23954	G2=ok	retained_kb=4103	glibc_free_kb=3986	G3=ok
145.0.7632.116	run2	pss_anon_kb=30380	named_kb=30243	named/pss=0.996	G1=ok	tracked_usable_kb=23683	glibc_inuse_kb=23965	G2=ok	retained_kb=4089	glibc_free_kb=3979	G3=ok
145.0.7632.116	run3	pss_anon_kb=30268	named_kb=30131	named/pss=0.995	G1=ok	tracked_usable_kb=23672	glibc_inuse_kb=23973	G2=ok	retained_kb=4040	glibc_free_kb=3863	G3=ok

chrome_ver=145.0.7632.116; 3 runs; MB, mean [min-max]
| holder | at peak | after load | transient (peak - after) |
|---|---|---|---|
| SpiderMonkey objects/atoms/GC malloc data |   6.10 [6.10-6.10] |   6.10 [6.10-6.10] |   0.00 [0.00-0.00] |
| SpiderMonkey GC heap (mmap) |   4.18 [4.14-4.25] |   4.18 [4.14-4.25] |   0.00 [0.00-0.00] |
| malloc free/retained + chunk slack (remainder of malloc mappings) |   3.98 [3.95-4.01] |   5.52 [5.48-5.55] |  -1.54 [-1.55--1.54] |
| DOM arena + text |   3.04 [3.03-3.04] |   2.49 [2.49-2.49] |   0.55 [0.55-0.55] |
| MCP session element maps |   2.22 [2.22-2.22] |   2.00 [2.00-2.00] |   0.22 [0.22-0.22] |
| a11y tree (built per snapshot) |   2.15 [2.14-2.15] |   1.04 [1.04-1.04] |   1.11 [1.10-1.11] |
| layout boxes |   1.90 [1.90-1.90] |   1.90 [1.90-1.90] |   0.00 [0.00-0.00] |
| computed styles (cascade) |   1.38 [1.38-1.38] |   1.38 [1.38-1.38] |   0.00 [0.00-0.00] |
| binary writable data (relocations, .data/.bss) |   1.16 [1.16-1.16] |   1.16 [1.16-1.16] |   0.00 [0.00-0.00] |
| SpiderMonkey parser/bytecode/source |   0.74 [0.73-0.76] |   0.74 [0.73-0.76] |   0.00 [0.00-0.00] |
| text shaping + fonts |   0.67 [0.67-0.67] |   0.67 [0.67-0.67] |   0.00 [0.00-0.00] |
| thread stacks |   0.47 [0.47-0.47] |   0.47 [0.47-0.47] |  -0.00 [-0.00--0.00] |
| HTML parser |   0.37 [0.37-0.37] |   0.37 [0.37-0.37] |   0.00 [0.00-0.00] |
| agent + MCP, other |   0.29 [0.29-0.29] |   0.24 [0.24-0.24] |   0.05 [0.05-0.05] |
| layout solve memo (per-node ComputedStyle copies) |   0.28 [0.28-0.28] |   0.28 [0.28-0.28] |   0.00 [0.00-0.00] |
| SpiderMonkey JIT code (mmap) |   0.18 [0.18-0.18] |   0.18 [0.18-0.18] |   0.00 [0.00-0.00] |
| network + async runtime |   0.14 [0.14-0.15] |   0.14 [0.14-0.15] |  -0.00 [-0.00--0.00] |
| other anonymous (unnamed) |   0.12 [0.12-0.12] |   0.12 [0.12-0.12] |   0.00 [0.00-0.00] |
| shared libraries' writable data |   0.12 [0.12-0.12] |   0.12 [0.12-0.12] |   0.00 [0.00-0.00] |
| SpiderMonkey JIT/IC |   0.09 [0.09-0.09] |   0.09 [0.09-0.09] |   0.00 [0.00-0.00] |
| stylesheets + selector index |   0.03 [0.03-0.03] |   0.03 [0.03-0.03] |   0.00 [0.00-0.00] |
| paint / display list |   0.03 [0.03-0.03] |   0.03 [0.03-0.03] |   0.00 [0.00-0.00] |
| JS bindings (DOM reflectors, realm setup) |   0.01 [0.01-0.01] |   0.01 [0.01-0.01] |   0.00 [0.00-0.00] |
| thread setup / libc / loader |   0.01 [0.01-0.01] |   0.01 [0.01-0.01] |   0.00 [0.00-0.00] |
| page state (manuk_page) |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |
| unnamed live heap |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |
| **Pss_Anon (smaps)** |  29.66 [29.56-29.74] |  29.27 [29.18-29.36] |   0.38 [0.38-0.38] |
PASS
