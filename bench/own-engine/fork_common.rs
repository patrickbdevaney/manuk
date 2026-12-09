// W7.T2.b: what does forking a process that already holds a warmed interpreter context cost? Shared by the Boa and Nova
// `fork` bins (include!d after the engine's `warm()`/`eval_str()` are defined). Same quantities as agent/src/bin/fork-probe.rs:
// child_fork_us = time from just before pipe()+fork() to the child running; private_dirty_kb after the child's own work.
// This file is the only bench code here that needs `unsafe` (fork/pipe/_exit); the engine benches stay forbid(unsafe_code).
use std::io::{Read, Write};
use std::os::unix::io::FromRawFd;
use std::time::Instant;
fn kb(field: &str, file: &str) -> u64 {
    std::fs::read_to_string(file).unwrap_or_default().lines().filter_map(|l| l.strip_prefix(field))
        .filter_map(|v| v.trim().trim_end_matches("kB").trim().parse::<u64>().ok()).sum()
}
fn main() {
    let a: Vec<String> = std::env::args().collect(); // fork <kernel.js> <children>
    let src = std::fs::read_to_string(&a[1]).unwrap();
    let n: usize = a[2].parse().unwrap();
    let mut e = warm();
    eval_str(&mut e, &src);
    eval_str(&mut e, "objs(10000); var token='parent'; var keep=[]; for(var i=0;i<1000;i++)keep.push('k'+i); 1");
    let threads = std::fs::read_dir("/proc/self/task").unwrap().count();
    assert_eq!(threads, 1, "refusing to fork with {threads} threads");
    let parent_rss = kb("VmRSS:", "/proc/self/status");
    let (mut fork_us, mut eval_us, mut pd, mut ok) = (0.0, 0.0, 0.0, 0);
    for idx in 0..n {
        let t0 = Instant::now();
        let mut fds = [0i32; 2];
        // SAFETY: single-threaded (asserted above), so the child may use the allocator and the engine; it leaves via _exit.
        let pid = unsafe { assert_eq!(libc::pipe(fds.as_mut_ptr()), 0); libc::fork() };
        assert!(pid >= 0, "fork failed");
        if pid == 0 {
            let f = t0.elapsed().as_secs_f64() * 1e6;
            let t = Instant::now();
            if std::env::var_os("FORK_MUTANT").is_none() { eval_str(&mut e, &format!("token='child{idx}'")); }
            let s = eval_str(&mut e, "fib(10); objs(100); token+':'+keep.length");
            let ev = t.elapsed().as_secs_f64() * 1e6;
            let p = kb("Private_Dirty:", "/proc/self/smaps");
            let mut w = unsafe { std::fs::File::from_raw_fd(fds[1]) };
            let _ = w.write_all(format!("{f} {ev} {p} {s}").as_bytes());
            unsafe { libc::_exit(0) };
        }
        unsafe { libc::close(fds[1]) };
        let mut out = String::new();
        unsafe { std::fs::File::from_raw_fd(fds[0]) }.read_to_string(&mut out).unwrap();
        let mut st = 0;
        unsafe { libc::waitpid(pid, &mut st, 0) };
        let v: Vec<&str> = out.split(' ').collect();
        if st == 0 && v.len() == 4 && v[3] == format!("child{idx}:1000") {
            ok += 1;
            fork_us += v[0].parse::<f64>().unwrap(); eval_us += v[1].parse::<f64>().unwrap(); pd += v[2].parse::<f64>().unwrap();
        } else { eprintln!("child {idx} bad: status {st} {out:?}"); }
    }
    let parent_ok = eval_str(&mut e, "token") == "parent";
    if ok != n || !parent_ok { eprintln!("RED: {ok}/{n} children own-token, parent_unchanged={parent_ok}"); std::process::exit(1); }
    let m = n as f64;
    println!("fork_child_us_mean\t{:.2}\nfork_child_first_eval_us_mean\t{:.2}\nfork_child_private_dirty_kb_mean\t{:.0}\nfork_parent_rss_kb\t{}", fork_us / m, eval_us / m, pd / m, parent_rss);
}
