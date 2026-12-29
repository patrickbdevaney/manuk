145.0.7632.116	run1	pss_anon_kb=35452	named_kb=35347	named/pss=0.997	G1=ok	tracked_usable_kb=29713	glibc_inuse_kb=29935	G2=ok	retained_kb=4031	glibc_free_kb=3933	G3=ok
145.0.7632.116	run2	pss_anon_kb=35180	named_kb=35075	named/pss=0.997	G1=ok	tracked_usable_kb=29714	glibc_inuse_kb=29932	G2=ok	retained_kb=3754	glibc_free_kb=3636	G3=ok
145.0.7632.116	run3	pss_anon_kb=35476	named_kb=35339	named/pss=0.996	G1=ok	tracked_usable_kb=29717	glibc_inuse_kb=29936	G2=ok	retained_kb=4027	glibc_free_kb=3972	G3=ok

chrome_ver=145.0.7632.116; 3 runs; MB, mean [min-max]
| holder | at peak | after load | transient (peak - after) |
|---|---|---|---|
| MCP session element maps |   6.61 [6.61-6.61] |   2.58 [2.58-2.59] |   4.03 [4.03-4.04] |
| SpiderMonkey objects/atoms/GC malloc data |   5.85 [5.84-5.85] |   6.45 [6.44-6.45] |  -0.60 [-0.60--0.60] |
| a11y tree (built per snapshot) |   4.16 [4.16-4.16] |   1.04 [1.04-1.04] |   3.12 [3.12-3.13] |
| malloc free/retained + chunk slack (remainder of malloc mappings) |   3.85 [3.67-3.94] |   6.72 [6.60-6.90] |  -2.87 [-2.99--2.67] |
| SpiderMonkey GC heap (mmap) |   3.46 [3.46-3.46] |   4.75 [4.75-4.75] |  -1.28 [-1.29--1.28] |
| DOM arena + text |   2.48 [2.48-2.48] |   2.49 [2.49-2.49] |  -0.01 [-0.01--0.01] |
| layout boxes |   1.90 [1.90-1.90] |   1.90 [1.90-1.90] |   0.00 [0.00-0.00] |
| computed styles (cascade) |   1.38 [1.38-1.38] |   1.38 [1.38-1.38] |   0.00 [0.00-0.00] |
| binary writable data (relocations, .data/.bss) |   1.16 [1.16-1.16] |   1.16 [1.16-1.16] |   0.00 [0.00-0.00] |
| SpiderMonkey parser/bytecode/source |   1.14 [1.14-1.14] |   1.16 [1.15-1.16] |  -0.01 [-0.01--0.01] |
| text shaping + fonts |   0.66 [0.66-0.66] |   0.66 [0.66-0.66] |   0.00 [0.00-0.00] |
| thread stacks |   0.46 [0.46-0.46] |   0.46 [0.46-0.46] |   0.00 [0.00-0.00] |
| network + async runtime |   0.40 [0.40-0.40] |   0.30 [0.30-0.30] |   0.10 [0.10-0.10] |
| HTML parser |   0.37 [0.37-0.37] |   0.37 [0.37-0.37] |   0.00 [0.00-0.00] |
| agent + MCP, other |   0.17 [0.17-0.17] |   0.15 [0.15-0.15] |   0.03 [0.03-0.03] |
| SpiderMonkey JIT code (mmap) |   0.13 [0.13-0.13] |   0.19 [0.19-0.19] |  -0.06 [-0.06--0.06] |
| shared libraries' writable data |   0.12 [0.12-0.12] |   0.12 [0.12-0.12] |   0.00 [0.00-0.00] |
| other anonymous (unnamed) |   0.10 [0.09-0.12] |   0.10 [0.09-0.12] |   0.00 [0.00-0.00] |
| SpiderMonkey JIT/IC |   0.05 [0.05-0.05] |   0.09 [0.09-0.09] |  -0.04 [-0.04--0.04] |
| stylesheets + selector index |   0.03 [0.03-0.03] |   0.03 [0.03-0.03] |   0.00 [0.00-0.00] |
| paint / display list |   0.03 [0.03-0.03] |   0.03 [0.03-0.03] |   0.00 [0.00-0.00] |
| JS bindings (DOM reflectors, realm setup) |   0.01 [0.01-0.01] |   0.01 [0.01-0.01] |  -0.00 [-0.00--0.00] |
| thread setup / libc / loader |   0.01 [0.01-0.01] |   0.01 [0.01-0.01] |   0.00 [0.00-0.00] |
| page state (manuk_page) |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |
| unnamed live heap |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |
| **Pss_Anon (smaps)** |  34.54 [34.36-34.64] |  32.14 [32.04-32.31] |   2.40 [2.28-2.61] |
PASS
