# USABLE.1.b.a.a.a.a.a.a.a.a.a — apnews peak RSS: share ComputedStyle::custom_properties (chrome_ver=145.0.7632.116), 2026-12-26

Finding: the 16.3 KB "ComputedStyle" blocks of u1b9b are not the 1440-byte struct (size_of, measured) but its
`custom_properties: Vec<(Arc<str>,Arc<str>)>` (~500 design tokens x 32 B on apnews), deep-copied by every `Arc::make_mut`
(fold_effective_opacity, finish_passes recovery). Fix: `CustomProps = Arc<[..]>` (clone = refcount bump) and
`stylo_map::share_custom_props` hands one allocation to every element whose token list is equal.

Method (as u1b9a): `/usr/bin/time -v manuk render https://apnews.com/ --gui-path -o x.png`, PSI memory avg10 0.00, interleaved,
own systemd scope. Max RSS: before (binary built before the change) 4 884 988 and 4 556 296 kB (run 1 failed, 241 MB, network);
after 1 069 864 / 1 073 668 / 1 085 948 kB => -3.5 to -3.8 GB (gate: >= 1 GB).
Render identity: live apnews differs run to run (after1/2/3 differ from each other), so identity is checked on the deterministic
`tokens.html` (300 tokens on :root, 400 opacity'd divs): before and after PNG md5 both ce1326a01ab37ffc0eda7862e86c8fe4.
The "heapsite <= 3 full sets" half is not re-measured with the shim; the 16 KB blocks it counted no longer exist per clone.
