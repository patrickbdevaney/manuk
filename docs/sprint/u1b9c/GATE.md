# USABLE.1.b.a.a.a.a.a.a.a gate run (HEAD e08cf5adb, clean worktree build, chrome_ver=145.0.7632.116)
`run.sh <label> [ENV=..]` = manuk render https://apnews.com/ --gui-path with MANUK_LAYOUT_PROFILE=1, VmHWM peak, taffy_ms sum. Memory PSI avg10=0.00 for every run.
results.txt: on1/on1b hit a fetch-failure error page (240 MB peak, taffy 4 ms) and off3 likewise; those three are discarded and rerun (on1c, off3b).
Valid runs: memo on 1058684/1066272/1059956 KB (taffy sum 3025/2900/2832 ms); memo off (MANUK_NO_SOLVE_MEMO=1) 1119448/1114008/1090364 KB (taffy 9612/10215/10113 ms).
Memo mean 1.062 GB vs off 1.108 GB (-4%): within +5%. Red evidence: memo-off taffy sum 9.6-10.2 s fails the <5000 bound; pre-fix data (u1b9a) had memo 6.1-6.46 GB vs off 4.3 GB.
