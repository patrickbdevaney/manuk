//! Renderer sandbox. macOS: a Seatbelt profile (`mod mac`, deny by default). Linux: Landlock for files (+ TCP bind/connect on ABI>=4) and a seccomp-bpf denylist for
//! sockets, exec and the kernel-attack-surface syscalls. Must run before the process creates any thread
//! (Landlock has no TSYNC; the filter is installed with TSYNC anyway).
//!
//! Filter shape (W7.S6.b): arch check, then an explicit DENY list (returns EPERM so a probe can observe the denial:
//! network, exec, ptrace, io_uring, bpf, userfaultfd, mount, setns...), then an ALLOWLIST of what `strace -f` saw the
//! renderer make over the gate corpus plus the closed runtime families, and finally KILL_PROCESS for everything else. File access is not a denylist matter: Landlock denies every
//! path that was not granted, whichever syscall (open/openat2/creat/io_uring) asks.

#[derive(Debug, PartialEq, Clone)]
pub enum Outcome {
    Enforced { landlock_abi: i64, net_rules: bool },
    Unsupported(String),
}

#[cfg(target_os = "linux")]
mod imp {
    use super::Outcome;
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    const CREATE: libc::c_long = 444;
    const ADD: libc::c_long = 445;
    const RESTRICT: libc::c_long = 446;
    const HANDLED_FS: u64 = 0x1FFF; // ABI1 set: execute..make_sym
    const READ_FILE: u64 = 1 << 2;
    const READ_DIR: u64 = 1 << 3;
    const NET_BIND: u64 = 1 << 0;
    const NET_CONNECT: u64 = 1 << 1;

    #[repr(C)]
    struct Attr {
        fs: u64,
        net: u64,
    }
    #[repr(C, packed)]
    struct PathBeneath {
        allowed: u64,
        fd: i32,
    }

    /// Roots a renderer may READ: libraries, fonts, kernel info. Not `/etc` (only its font config), `$HOME`, `/tmp`, `/run`.
    pub const READ_ROOTS: &[&str] = &[
        "/usr",
        "/lib",
        "/lib64",
        "/lib32",
        "/bin",
        "/sbin",
        "/proc/self",
        "/proc/cpuinfo",
        "/proc/meminfo",
        "/proc/sys/vm",
        "/sys/devices/system/cpu",
        "/dev/urandom",
        "/dev/null",
        "/etc/fonts",
        "/etc/ld.so.cache",
        "/etc/localtime",
        "/etc/timezone",
    ];

    fn grant(ruleset: i32, path: &Path) {
        let Ok(c) = CString::new(path.as_os_str().as_bytes()) else {
            return;
        };
        let fd = unsafe { libc::open(c.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
        if fd < 0 {
            return;
        }
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        let is_dir = unsafe { libc::fstat(fd, &mut st) } == 0
            && (st.st_mode & libc::S_IFMT) == libc::S_IFDIR;
        let allowed = if is_dir {
            READ_FILE | READ_DIR
        } else {
            READ_FILE
        };
        let rule = PathBeneath { allowed, fd };
        unsafe { libc::syscall(ADD, ruleset, 1, &rule as *const _, 0) };
        unsafe { libc::close(fd) };
    }

    fn landlock() -> Result<(i64, bool), String> {
        let abi = unsafe { libc::syscall(CREATE, std::ptr::null::<u8>(), 0usize, 1u32) } as i64;
        if abi < 1 {
            return Err(format!(
                "landlock unavailable: {}",
                std::io::Error::last_os_error()
            ));
        }
        let net = abi >= 4;
        let attr = Attr {
            fs: HANDLED_FS,
            net: if net { NET_BIND | NET_CONNECT } else { 0 },
        };
        let size = if net { 16 } else { 8 };
        let fd = unsafe { libc::syscall(CREATE, &attr as *const _, size as usize, 0u32) } as i32;
        if fd < 0 {
            return Err(format!(
                "landlock_create_ruleset: {}",
                std::io::Error::last_os_error()
            ));
        }
        for r in READ_ROOTS {
            grant(fd, Path::new(r));
        }
        unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) };
        let rc = unsafe { libc::syscall(RESTRICT, fd, 0u32) };
        unsafe { libc::close(fd) };
        if rc != 0 {
            return Err(format!(
                "landlock_restrict_self: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok((abi, net))
    }

    // --- seccomp-bpf ---
    #[repr(C)]
    struct SockFilter {
        code: u16,
        jt: u8,
        jf: u8,
        k: u32,
    }
    #[repr(C)]
    struct SockFprog {
        len: u16,
        filter: *const SockFilter,
    }
    const BPF_LD_W_ABS: u16 = 0x20;
    const BPF_JEQ_K: u16 = 0x15;
    const BPF_RET_K: u16 = 0x06;
    const RET_ALLOW: u32 = 0x7fff_0000;
    const RET_KILL_PROCESS: u32 = 0x8000_0000;
    const RET_ERRNO: u32 = 0x0005_0000;
    #[cfg(target_arch = "x86_64")]
    const AUDIT_ARCH: u32 = 0xC000_003E;
    #[cfg(target_arch = "aarch64")]
    const AUDIT_ARCH: u32 = 0xC000_00B7;

    /// Syscalls the renderer never needs; each returns EPERM (so a probe can observe the denial, and a stray call
    /// in engine code fails loudly instead of killing the process).
    fn denied() -> Vec<i64> {
        let mut v: Vec<i64> = vec![
            libc::SYS_socket,
            libc::SYS_socketpair,
            libc::SYS_connect,
            libc::SYS_bind,
            libc::SYS_listen,
            libc::SYS_accept,
            libc::SYS_accept4,
            libc::SYS_execve,
            libc::SYS_execveat,
            libc::SYS_ptrace,
            libc::SYS_process_vm_readv,
            libc::SYS_process_vm_writev,
            libc::SYS_mount,
            libc::SYS_umount2,
            libc::SYS_pivot_root,
            libc::SYS_chroot,
            libc::SYS_setns,
            libc::SYS_unshare,
            libc::SYS_bpf,
            libc::SYS_perf_event_open,
            libc::SYS_userfaultfd,
            libc::SYS_keyctl,
            libc::SYS_add_key,
            libc::SYS_request_key,
            libc::SYS_kexec_load,
            libc::SYS_init_module,
            libc::SYS_finit_module,
            libc::SYS_delete_module,
            libc::SYS_open_by_handle_at,
            libc::SYS_name_to_handle_at,
            libc::SYS_io_uring_setup,
            libc::SYS_io_uring_enter,
            libc::SYS_io_uring_register,
            libc::SYS_pidfd_open,
            libc::SYS_pidfd_getfd,
            libc::SYS_kcmp,
            libc::SYS_reboot,
            libc::SYS_swapon,
            libc::SYS_swapoff,
            libc::SYS_setuid,
            libc::SYS_setgid,
            libc::SYS_setreuid,
            libc::SYS_setregid,
            libc::SYS_setresuid,
            libc::SYS_setresgid,
            libc::SYS_capset,
            libc::SYS_symlink,
            libc::SYS_symlinkat,
            libc::SYS_link,
            libc::SYS_linkat,
            libc::SYS_mknod,
            libc::SYS_mknodat,
            libc::SYS_fanotify_init,
            libc::SYS_inotify_init,
            libc::SYS_inotify_init1,
        ];
        v.sort();
        v.dedup();
        v
    }

    /// The syscalls a renderer may make: everything `strace -f` saw the renderer (SpiderMonkey + Stylo + text) make
    /// over the gate corpus, plus the closed glibc/Rust-runtime families that code reaches on error or teardown paths
    /// (exit, signals, timers, futex, epoll, mmap family, read-only stat/readlink). Anything else — including every
    /// syscall nobody has ever thought of — kills the process: the renderer is the one place where "unknown" must mean "no".
    /// The broker-socket calls (sendto/recvfrom/sendmsg/recvmsg/shutdown/getsockopt) are allowed; creating sockets is not.
    pub fn allowed() -> Vec<i64> {
        let mut v: Vec<i64> = vec![
            libc::SYS_read,
            libc::SYS_write,
            libc::SYS_readv,
            libc::SYS_writev,
            libc::SYS_pread64,
            libc::SYS_pwrite64,
            libc::SYS_close,
            libc::SYS_lseek,
            libc::SYS_openat,
            libc::SYS_fstat,
            libc::SYS_newfstatat,
            libc::SYS_statx,
            libc::SYS_statfs,
            libc::SYS_fstatfs,
            libc::SYS_readlinkat,
            libc::SYS_faccessat,
            libc::SYS_faccessat2,
            libc::SYS_getdents64,
            libc::SYS_getcwd,
            libc::SYS_fcntl,
            libc::SYS_ioctl,
            libc::SYS_dup,
            libc::SYS_dup3,
            libc::SYS_pipe2,
            libc::SYS_flock,
            libc::SYS_ftruncate,
            libc::SYS_fadvise64,
            libc::SYS_mmap,
            libc::SYS_munmap,
            libc::SYS_mprotect,
            libc::SYS_mremap,
            libc::SYS_madvise,
            libc::SYS_brk,
            libc::SYS_mincore,
            libc::SYS_msync,
            libc::SYS_mlock,
            libc::SYS_munlock,
            libc::SYS_membarrier,
            libc::SYS_memfd_create,
            libc::SYS_futex,
            libc::SYS_set_robust_list,
            libc::SYS_get_robust_list,
            libc::SYS_set_tid_address,
            libc::SYS_rseq,
            libc::SYS_clone,
            libc::SYS_clone3,
            libc::SYS_exit,
            libc::SYS_exit_group,
            libc::SYS_sched_yield,
            libc::SYS_sched_getaffinity,
            libc::SYS_sched_setaffinity,
            libc::SYS_sched_getparam,
            libc::SYS_sched_getscheduler,
            libc::SYS_sched_get_priority_max,
            libc::SYS_sched_get_priority_min,
            libc::SYS_setpriority,
            libc::SYS_getpriority,
            libc::SYS_rt_sigaction,
            libc::SYS_rt_sigprocmask,
            libc::SYS_rt_sigreturn,
            libc::SYS_rt_sigtimedwait,
            libc::SYS_sigaltstack,
            libc::SYS_tgkill,
            libc::SYS_tkill,
            libc::SYS_restart_syscall,
            libc::SYS_wait4,
            libc::SYS_waitid,
            libc::SYS_clock_gettime,
            libc::SYS_clock_getres,
            libc::SYS_clock_nanosleep,
            libc::SYS_nanosleep,
            libc::SYS_gettimeofday,
            libc::SYS_timerfd_create,
            libc::SYS_timerfd_settime,
            libc::SYS_timerfd_gettime,
            libc::SYS_eventfd2,
            libc::SYS_epoll_create1,
            libc::SYS_epoll_ctl,
            libc::SYS_epoll_pwait,
            libc::SYS_ppoll,
            libc::SYS_pselect6,
            libc::SYS_getpid,
            libc::SYS_getppid,
            libc::SYS_gettid,
            libc::SYS_getuid,
            libc::SYS_geteuid,
            libc::SYS_getgid,
            libc::SYS_getegid,
            libc::SYS_getrandom,
            libc::SYS_uname,
            libc::SYS_sysinfo,
            libc::SYS_getrlimit,
            libc::SYS_prlimit64,
            libc::SYS_getrusage,
            libc::SYS_capget,
            libc::SYS_getcpu,
            libc::SYS_prctl,
            libc::SYS_arch_prctl,
            libc::SYS_sendto,
            libc::SYS_recvfrom,
            libc::SYS_sendmsg,
            libc::SYS_recvmsg,
            libc::SYS_shutdown,
            libc::SYS_getsockopt,
            libc::SYS_getsockname,
            libc::SYS_getpeername,
            // Landlock/seccomp themselves are already done by the time the filter bites, but a respawn path may
            // re-enter; they only ever narrow.
            libc::SYS_landlock_create_ruleset,
            libc::SYS_landlock_add_rule,
            libc::SYS_landlock_restrict_self,
            libc::SYS_seccomp,
        ];
        #[cfg(target_arch = "x86_64")]
        v.extend([
            libc::SYS_open,
            libc::SYS_stat,
            libc::SYS_lstat,
            libc::SYS_access,
            libc::SYS_readlink,
            libc::SYS_poll,
            libc::SYS_select,
            libc::SYS_pipe,
            libc::SYS_dup2,
            libc::SYS_getdents,
            libc::SYS_time,
            libc::SYS_epoll_create,
            libc::SYS_epoll_wait,
            libc::SYS_sigaltstack,
        ]);
        v.sort();
        v.dedup();
        v
    }

    /// Test seam: a syscall that is on neither list (so the filter must kill the process that makes it).
    pub const PROBE_UNLISTED: i64 = libc::SYS_personality;

    fn seccomp() -> Result<usize, String> {
        let d = denied();
        let a = allowed();
        debug_assert!(a.iter().all(|n| !d.contains(n)));
        let mut p: Vec<SockFilter> = Vec::new();
        let ins = |code, jt, jf, k| SockFilter { code, jt, jf, k };
        p.push(ins(BPF_LD_W_ABS, 0, 0, 4)); // seccomp_data.arch
        p.push(ins(BPF_JEQ_K, 1, 0, AUDIT_ARCH));
        p.push(ins(BPF_RET_K, 0, 0, RET_KILL_PROCESS));
        p.push(ins(BPF_LD_W_ABS, 0, 0, 0)); // seccomp_data.nr
        for nr in &d {
            p.push(ins(BPF_JEQ_K, 0, 1, *nr as u32));
            p.push(ins(BPF_RET_K, 0, 0, RET_ERRNO | libc::EPERM as u32));
        }
        // Allowlist: anything not named is KILLed (default-deny), after the explicit EPERM denials above.
        for nr in &a {
            p.push(ins(BPF_JEQ_K, 0, 1, *nr as u32));
            p.push(ins(BPF_RET_K, 0, 0, RET_ALLOW));
        }
        p.push(ins(BPF_RET_K, 0, 0, RET_KILL_PROCESS));
        let prog = SockFprog {
            len: p.len() as u16,
            filter: p.as_ptr(),
        };
        unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) };
        // SECCOMP_SET_MODE_FILTER = 1, SECCOMP_FILTER_FLAG_TSYNC = 1
        let rc = unsafe { libc::syscall(libc::SYS_seccomp, 1, 1u64, &prog as *const _) };
        if rc != 0 {
            return Err(format!("seccomp: {}", std::io::Error::last_os_error()));
        }
        Ok(d.len())
    }

    pub fn enter() -> Outcome {
        let (abi, net) = match landlock() {
            Ok(x) => x,
            Err(e) => return Outcome::Unsupported(e),
        };
        if let Err(e) = seccomp() {
            return Outcome::Unsupported(e);
        }
        Outcome::Enforced {
            landlock_abi: abi,
            net_rules: net,
        }
    }

    /// Mutation seam for the red gate: install only the seccomp half / only the landlock half.
    pub fn enter_partial(landlock_on: bool, seccomp_on: bool) -> Outcome {
        let mut abi = 0;
        let mut net = false;
        if landlock_on {
            match landlock() {
                Ok(x) => (abi, net) = x,
                Err(e) => return Outcome::Unsupported(e),
            }
        }
        if seccomp_on {
            if let Err(e) = seccomp() {
                return Outcome::Unsupported(e);
            }
        }
        Outcome::Enforced {
            landlock_abi: abi,
            net_rules: net,
        }
    }
}

#[cfg(target_os = "linux")]
pub use imp::{allowed, enter, enter_partial, PROBE_UNLISTED, READ_ROOTS};

/// FL.S1.f.a: the macOS profile. Deny by default: no network, no exec or fork, no mach services, and file reads only
/// of the system roots the renderer needs (fonts, libraries, time zone). `sandbox_init` is deprecated by Apple but is
/// what Chrome and Firefox confine their renderers with.
#[cfg(target_os = "macos")]
mod mac {
    use super::Outcome;
    use std::ffi::{CStr, CString};
    use std::os::raw::{c_char, c_int};

    extern "C" {
        fn sandbox_init(profile: *const c_char, flags: u64, errorbuf: *mut *mut c_char) -> c_int;
        fn sandbox_free_error(errorbuf: *mut c_char);
    }

    // Later rules win. `/System/Volumes/Data` is the user data volume (so `/System/Volumes/Data/Users/x` IS `~x`):
    // it must be taken back out of the `/System` grant. The cryptexes there hold the OS's own libraries.
    const PROFILE: &str = r#"(version 1)
(deny default)
(allow sysctl-read)
(allow signal (target self))
(allow file-read*
    (literal "/")
    (subpath "/System")
    (subpath "/usr/lib")
    (subpath "/usr/share")
    (subpath "/Library/Fonts")
    (subpath "/private/var/db/timezone")
    (literal "/private/etc/localtime")
    (literal "/dev/null")
    (literal "/dev/random")
    (literal "/dev/urandom"))
(allow file-read-metadata (literal "/etc") (literal "/var") (literal "/tmp"))
(deny file-read* (subpath "/System/Volumes"))
(allow file-read* (subpath "/System/Volumes/Preboot/Cryptexes"))
(allow file-write-data (literal "/dev/null"))
"#;

    pub fn enter() -> Outcome {
        let profile = CString::new(PROFILE).expect("no NUL in the profile");
        let mut err: *mut c_char = std::ptr::null_mut();
        // flags 0: `profile` is the profile's text, not the name of a built-in one.
        if unsafe { sandbox_init(profile.as_ptr(), 0, &mut err) } == 0 {
            return Outcome::Enforced {
                landlock_abi: 0,
                net_rules: true,
            };
        }
        let why = if err.is_null() {
            "unknown error".to_string()
        } else {
            let s = unsafe { CStr::from_ptr(err) }
                .to_string_lossy()
                .into_owned();
            unsafe { sandbox_free_error(err) };
            s
        };
        Outcome::Unsupported(format!("sandbox_init: {why}"))
    }

    /// The Linux gate's mutation seam has no halves here: one profile covers files and network.
    pub fn enter_partial(_landlock_on: bool, _seccomp_on: bool) -> Outcome {
        enter()
    }
}

#[cfg(target_os = "macos")]
pub use mac::{enter, enter_partial};

/// Whether GUI tabs may be isolated **by default**: a Linux kernel with Landlock, asked from the parent without
/// restricting it. False on a kernel before 5.13, with Landlock off, or in a container that blocks the syscall.
/// macOS is false until its tabs have the parity Linux has; `MANUK_ISOLATE=1` opts in there.
pub fn supported() -> bool {
    #[cfg(target_os = "linux")]
    {
        // landlock_create_ruleset(NULL, 0, LANDLOCK_CREATE_RULESET_VERSION) returns the ABI version.
        unsafe { libc::syscall(444, std::ptr::null::<u8>(), 0usize, 1u32) >= 1 }
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn enter() -> Outcome {
    Outcome::Unsupported("renderer sandbox exists on Linux and macOS only".into())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn enter_partial(_landlock_on: bool, _seccomp_on: bool) -> Outcome {
    enter()
}
