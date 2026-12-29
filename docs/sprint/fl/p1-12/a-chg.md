145.0.7632.116	run1	pss_anon_kb=35484	named_kb=35347	named/pss=0.996	G1=ok	tracked_usable_kb=29995	glibc_inuse_kb=30213	G2=ok	retained_kb=4045	glibc_free_kb=3959	G3=ok
145.0.7632.116	run2	pss_anon_kb=35788	named_kb=35683	named/pss=0.997	G1=ok	tracked_usable_kb=29994	glibc_inuse_kb=30210	G2=ok	retained_kb=4138	glibc_free_kb=4022	G3=ok
145.0.7632.116	run3	pss_anon_kb=35768	named_kb=35663	named/pss=0.997	G1=ok	tracked_usable_kb=30005	glibc_inuse_kb=30215	G2=ok	retained_kb=4075	glibc_free_kb=4017	G3=ok

chrome_ver=145.0.7632.116; 3 runs; MB, mean [min-max]
| holder | at peak | after load | transient (peak - after) |
|---|---|---|---|
| MCP session element maps |   6.61 [6.61-6.62] |   2.58 [2.58-2.58] |   4.04 [4.03-4.04] |
| SpiderMonkey objects/atoms/GC malloc data |   5.87 [5.86-5.88] |   6.47 [6.46-6.48] |  -0.60 [-0.60--0.60] |
| a11y tree (built per snapshot) |   4.16 [4.16-4.16] |   1.04 [1.04-1.04] |   3.12 [3.12-3.12] |
| malloc free/retained + chunk slack (remainder of malloc mappings) |   3.99 [3.95-4.04] |   6.38 [6.05-6.70] |  -2.39 [-2.75--2.07] |
| SpiderMonkey GC heap (mmap) |   3.35 [3.17-3.46] |   4.70 [4.64-4.75] |  -1.35 [-1.47--1.28] |
| DOM arena + text |   2.48 [2.48-2.48] |   2.49 [2.48-2.49] |  -0.01 [-0.01--0.01] |
| layout boxes |   2.04 [2.04-2.04] |   2.04 [2.04-2.04] |   0.00 [0.00-0.00] |
| computed styles (cascade) |   1.38 [1.38-1.38] |   1.38 [1.38-1.38] |   0.00 [0.00-0.00] |
| binary writable data (relocations, .data/.bss) |   1.16 [1.16-1.16] |   1.16 [1.16-1.16] |   0.00 [0.00-0.00] |
| SpiderMonkey parser/bytecode/source |   1.14 [1.14-1.15] |   1.16 [1.15-1.16] |  -0.01 [-0.01--0.01] |
| text shaping + fonts |   0.66 [0.66-0.66] |   0.66 [0.66-0.66] |   0.00 [0.00-0.00] |
| thread stacks |   0.46 [0.46-0.46] |   0.46 [0.46-0.46] |  -0.00 [-0.00-0.00] |
| network + async runtime |   0.40 [0.40-0.40] |   0.30 [0.30-0.30] |   0.10 [0.10-0.10] |
| HTML parser |   0.37 [0.37-0.37] |   0.37 [0.37-0.37] |   0.00 [0.00-0.00] |
| agent + MCP, other |   0.17 [0.17-0.17] |   0.15 [0.15-0.15] |   0.03 [0.03-0.03] |
| SpiderMonkey JIT code (mmap) |   0.13 [0.13-0.13] |   0.19 [0.19-0.19] |  -0.06 [-0.06--0.06] |
| shared libraries' writable data |   0.12 [0.12-0.12] |   0.12 [0.12-0.12] |   0.00 [0.00-0.00] |
| layout solve memo (per-node ComputedStyle copies) |   0.12 [0.08-0.14] |   0.12 [0.08-0.14] |   0.00 [0.00-0.00] |
| other anonymous (unnamed) |   0.10 [0.09-0.12] |   0.10 [0.09-0.12] |   0.00 [0.00-0.00] |
| SpiderMonkey JIT/IC |   0.05 [0.05-0.05] |   0.09 [0.09-0.09] |  -0.04 [-0.04--0.04] |
| stylesheets + selector index |   0.03 [0.03-0.03] |   0.03 [0.03-0.03] |   0.00 [0.00-0.00] |
| paint / display list |   0.03 [0.03-0.03] |   0.03 [0.03-0.03] |   0.00 [0.00-0.00] |
| JS bindings (DOM reflectors, realm setup) |   0.01 [0.01-0.01] |   0.01 [0.01-0.01] |  -0.00 [-0.00--0.00] |
| thread setup / libc / loader |   0.01 [0.01-0.01] |   0.01 [0.01-0.01] |   0.00 [0.00-0.00] |
| page state (manuk_page) |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |
| unnamed live heap |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |   0.00 [0.00-0.00] |
| **Pss_Anon (smaps)** |  34.84 [34.65-34.95] |  32.02 [31.73-32.31] |   2.82 [2.34-3.20] |
PASS
