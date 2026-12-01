//! Renderer sandbox (Linux): Landlock for files (+ TCP bind/connect on ABI>=4) and a seccomp-bpf denylist for
//! sockets, exec and the kernel-attack-surface syscalls. Must run before the process creates any thread
//! (Landlock has no TSYNC; the filter is installed with TSYNC anyway).
//!
//! Why a denylist, not an allowlist: a SpiderMonkey+Stylo process touches several hundred syscalls across glibc
//! versions, and an allowlist that is wrong kills the renderer at random. The denylist closes exactly the
//! capabilities the design promises the broker alone has (network, exec, new files) and the escalation primitives
//! (ptrace, io_uring, bpf, userfaultfd, mount, setns...). File access is not a denylist matter: Landlock denies every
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

    fn seccomp() -> Result<usize, String> {
        let d = denied();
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
        p.push(ins(BPF_RET_K, 0, 0, RET_ALLOW));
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
pub use imp::{enter, enter_partial, READ_ROOTS};

#[cfg(not(target_os = "linux"))]
pub fn enter() -> Outcome {
    Outcome::Unsupported(
        "renderer sandbox is Linux-only (Windows/macOS profiles are Part IV items)".into(),
    )
}
