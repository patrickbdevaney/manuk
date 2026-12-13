//! OS video decode in a confined child (W7.H8.e, reviewed as SEC.DID.7.d).
//!
//! The rung for the codecs this crate does not ship a decoder for: H.264 High/Main (OpenH264 reads
//! Constrained Baseline only), VP8, VP9, HEVC. The constitution forbids *owning* patented codecs; it
//! does not forbid asking the operating system for one it already has. This module is that ask: it
//! hands the container bytes to the system `ffmpeg` executable and reads raw RGBA frames back. No
//! `ffmpeg` => [`VideoError::Unsupported`], the same honest refusal as before.
//!
//! ## The child is hostile-input territory, so it is confined before `execve`
//!
//! The bytes come from a web page (I6). ffmpeg is a large C parser; we assume it can be exploited and
//! bound what an exploited ffmpeg can do. Everything below is applied in the forked child, between
//! `fork` and `execve` (inherited across exec, cannot be undone: `PR_SET_NO_NEW_PRIVS`):
//!
//! * **seccomp-bpf denylist** — `socket`, `socketpair`, `connect`, `bind`, `listen`, `accept*`,
//!   `ptrace`, `process_vm_*`, `io_uring_*`, `bpf`, `perf_event_open`, `userfaultfd`, `mount`,
//!   `unshare`, `setns`, `keyctl`, module loading, … return `EPERM`. A denylist, not an allowlist:
//!   ffmpeg's syscall set depends on the distro build, and a default-KILL filter that is wrong for
//!   one build turns into "video silently never plays". The network/attack-surface families are
//!   what an exploit needs to reach anything, and they are closed.
//! * **Landlock (fs)** — read-only: system library roots, `/etc/ld.so.cache`, a few `/proc/self`,
//!   `/sys` cpu files, and the private tmp dir holding the input. **Execute**: only the resolved
//!   ffmpeg binary and the ELF loader (so a re-exec can only be ffmpeg again, still confined).
//!   **Write: nothing** — output is the stdout pipe.
//! * **Landlock (net, ABI >= 4)** — TCP bind/connect handled and never granted (belt to seccomp's braces).
//! * **rlimits** — CPU [`CPU_SECS`], address space [`MAX_AS`], file size 0, core 0, 64 fds.
//! * **wall clock** — the parent kills the child after [`WALL_SECS`]; output stops at [`MAX_BYTES`].
//! * **argv** — the demuxer is forced from *our* sniff (`-f mov` / `-f matroska`), never ffmpeg's
//!   probe, so page bytes cannot select the HLS/concat/playlist demuxers; `-protocol_whitelist file`.
//!   The environment is cleared.
//!
//! The parent prepares every byte the child needs (BPF program, Landlock ruleset fd, CStrings)
//! before `fork`; the `pre_exec` hook only makes raw syscalls (async-signal-safe, no allocation).

use crate::video::{Frame, VideoError};
use crate::{Container, Track, TrackKind};
use std::ffi::CString;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::Duration;

/// RGBA budget for one decoded clip.
pub const MAX_BYTES: usize = 192 * 1024 * 1024;
/// Widest picture we keep. Wider sources are downscaled (aspect preserved).
pub const MAX_WIDTH: u32 = 640;
/// Largest container we hand to the child.
pub const MAX_INPUT: usize = 256 * 1024 * 1024;
/// RLIMIT_CPU for the child (seconds of CPU across its threads).
pub const CPU_SECS: u64 = 60;
/// Wall-clock cap; the parent kills the child after this.
pub const WALL_SECS: u64 = 60;
/// RLIMIT_AS for the child.
pub const MAX_AS: u64 = 4 << 30;

/// Which confinement layers to apply. Production always uses [`Confine::ALL`]; the other values
/// exist so the hostile-bytes gate can show each layer is load-bearing (see `tests/osdec_confine.rs`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Confine {
    pub seccomp: bool,
    pub landlock: bool,
}
impl Confine {
    pub const ALL: Confine = Confine {
        seccomp: true,
        landlock: true,
    };
    pub const NONE: Confine = Confine {
        seccomp: false,
        landlock: false,
    };
}

/// The system ffmpeg, resolved once from `MANUK_FFMPEG` or `PATH` to an absolute regular file.
pub fn ffmpeg() -> Option<&'static Path> {
    static F: OnceLock<Option<PathBuf>> = OnceLock::new();
    F.get_or_init(|| {
        if std::env::var_os("MANUK_NO_OS_DECODER").is_some() {
            return None;
        }
        let cands: Vec<PathBuf> = match std::env::var_os("MANUK_FFMPEG") {
            Some(p) => vec![PathBuf::from(p)],
            None => std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
                .map(|d| d.join("ffmpeg"))
                .collect(),
        };
        cands
            .into_iter()
            .filter(|p| p.is_absolute())
            .filter_map(|p| std::fs::canonicalize(p).ok())
            .find(|p| p.metadata().map(|m| m.is_file()).unwrap_or(false))
    })
    .as_deref()
}

/// Can the OS rung take this track at all (a system decoder exists and the track is video)?
pub fn available() -> bool {
    ffmpeg().is_some()
}

/// What the confined child returned.
pub struct ChildOut {
    pub stdout: Vec<u8>,
    pub truncated: bool,
    /// `None` when killed by the wall-clock cap.
    pub status: Option<std::process::ExitStatus>,
    pub timed_out: bool,
}

/// Output geometry for `track` after the width cap: (w, h, bytes per frame).
fn geometry(track: &Track) -> (u32, u32, usize) {
    let w = (track.width.min(MAX_WIDTH)) & !1;
    let h = ((track.height as u64 * w as u64 / track.width as u64) as u32) & !1;
    let (w, h) = (w.max(2), h.max(2));
    (w, h, (w * h * 4) as usize)
}

/// How many frames fit the eager RGBA budget for `track`.
pub fn eager_capacity(track: &Track) -> usize {
    (MAX_BYTES / geometry(track).2).max(1)
}

/// Presentation times of `track`, ascending.
fn sorted_times(track: &Track) -> Vec<f64> {
    let mut times: Vec<f64> = track
        .samples
        .iter()
        .map(|s| s.presentation_start())
        .collect();
    times.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    times
}

/// Decode `track`'s video out of the whole container `buffer` into a frame list (presentation order).
pub fn decode(track: &Track, buffer: &[u8]) -> Result<(Vec<Frame>, bool), VideoError> {
    let max_frames = eager_capacity(track);
    decode_window(track, buffer, 0, max_frames)
}

/// Decode `count` frames starting at presentation index `first` (W7.H8.a: lazy windows, so a clip
/// longer than the eager budget plays whole with only one window resident). The child seeks to the
/// midpoint between frame `first-1` and `first`, so index alignment survives timestamp rounding.
/// Returns `(frames, truncated)`; `truncated` means the RGBA cap cut the output short.
pub fn decode_window(
    track: &Track,
    buffer: &[u8],
    first: usize,
    count: usize,
) -> Result<(Vec<Frame>, bool), VideoError> {
    let codec = track.codec.clone().unwrap_or_else(|| "unknown".into());
    if track.kind != TrackKind::Video || track.width == 0 || track.height == 0 {
        return Err(VideoError::Unsupported("not a sized video track".into()));
    }
    let Some(bin) = ffmpeg() else {
        return Err(VideoError::Unsupported(format!(
            "{codec} (no system ffmpeg)"
        )));
    };
    let demuxer = match crate::sniff(buffer) {
        Container::Mp4 => "mov",
        Container::WebM => "matroska",
        Container::Unknown => {
            return Err(VideoError::Unsupported(format!(
                "{codec} in unknown container"
            )))
        }
    };
    if buffer.len() > MAX_INPUT {
        return Err(VideoError::Failed(format!(
            "container over {MAX_INPUT} bytes"
        )));
    }
    let (w, h, frame_bytes) = geometry(track);
    let count = count.clamp(1, eager_capacity(track));
    let times = sorted_times(track);

    let scale = format!("scale={w}:{h}");
    let nframes = count.to_string();
    let seek = if first > 0 && first < times.len() {
        Some(format!("{:.6}", (times[first - 1] + times[first]) / 2.0))
    } else {
        None
    };
    let mut args: Vec<&str> = vec![
        "-v",
        "error",
        "-nostdin",
        "-hide_banner",
        "-protocol_whitelist",
        "file",
    ];
    if let Some(ss) = &seek {
        args.extend(["-ss", ss]);
    }
    args.extend([
        "-f",
        demuxer,
        "-i",
        "@IN",
        "-map",
        "0:v:0",
        "-an",
        "-sn",
        "-dn",
        "-fps_mode",
        "passthrough",
        "-vf",
        &scale,
        "-frames:v",
        &nframes,
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "pipe:1",
    ]);
    let out = run_confined(bin, &args, buffer, count * frame_bytes, Confine::ALL)
        .map_err(|e| VideoError::Failed(format!("os decoder: {e}")))?;
    if out.timed_out {
        return Err(VideoError::Failed("os decoder: wall-clock cap".into()));
    }

    let frames: Vec<Frame> = out
        .stdout
        .chunks_exact(frame_bytes)
        .enumerate()
        .map(|(i, px)| Frame {
            width: w,
            height: h,
            rgba: px.to_vec(),
            presentation_time: times
                .get(first + i)
                .copied()
                .unwrap_or((first + i) as f64 / 30.0),
        })
        .collect();
    if frames.is_empty() {
        return Err(VideoError::Failed("os decoder produced no frames".into()));
    }
    Ok((frames, out.truncated))
}

/// Run `program args` (where the literal arg `@IN` is replaced by the path of a private copy of
/// `input`) under `confine`, collecting at most `max_out` bytes of stdout. Linux only.
///
/// `program` is always the resolved system ffmpeg in production ([`decode`]); the hostile-bytes gate
/// also calls this directly with hostile argv to show what the *confinement* (not ffmpeg's own
/// options) permits.
pub fn run_confined(
    program: &Path,
    args: &[&str],
    input: &[u8],
    max_out: usize,
    confine: Confine,
) -> std::io::Result<ChildOut> {
    let dir = tempdir()?;
    let inpath = dir.0.join("in");
    std::fs::write(&inpath, input)?;
    let prog = std::fs::canonicalize(program)?;

    let mut cmd = Command::new(&prog);
    for a in args {
        if *a == "@IN" {
            cmd.arg(&inpath);
        } else {
            cmd.arg(a);
        }
    }
    cmd.env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .current_dir(&dir.0);

    #[cfg(target_os = "linux")]
    let prepared = sys::Prepared::new(&prog, &dir.0, confine)?;
    #[cfg(target_os = "linux")]
    {
        let p = prepared.for_child();
        // SAFETY: the closure only makes raw syscalls on data prepared before fork (no allocation,
        // no locks): prctl, setrlimit, landlock_restrict_self, seccomp.
        unsafe {
            cmd.pre_exec(move || p.apply());
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = confine;
        return Err(std::io::Error::other(
            "os decoder confinement is linux-only",
        ));
    }

    let mut child = cmd.spawn()?;
    #[cfg(target_os = "linux")]
    drop(prepared); // closes the parent's copy of the ruleset fd
    let pid = child.id() as libc::pid_t;
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let fired = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (d2, f2) = (done.clone(), fired.clone());
    let killer = std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + Duration::from_secs(WALL_SECS);
        while std::time::Instant::now() < deadline {
            if d2.load(std::sync::atomic::Ordering::Acquire) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if !d2.load(std::sync::atomic::Ordering::Acquire) {
            f2.store(true, std::sync::atomic::Ordering::Release);
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
    });

    let mut so = child.stdout.take().expect("piped");
    // Reserved up front: a growing Vec transiently holds ~2x the window.
    let mut stdout = Vec::with_capacity(max_out.min(256 << 20));
    let mut truncated = false;
    let mut buf = vec![0u8; 1 << 16];
    loop {
        match so.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if stdout.len() + n > max_out {
                    stdout.extend_from_slice(&buf[..max_out - stdout.len()]);
                    truncated = true;
                    break;
                }
                stdout.extend_from_slice(&buf[..n]);
            }
        }
    }
    drop(so);
    if truncated {
        let _ = child.kill();
    }
    let status = child.wait().ok();
    done.store(true, std::sync::atomic::Ordering::Release);
    let _ = killer.join();
    let timed_out = fired.load(std::sync::atomic::Ordering::Acquire);
    Ok(ChildOut {
        stdout,
        truncated,
        status: if timed_out { None } else { status },
        timed_out,
    })
}

/// A private 0700 temp dir removed on drop.
struct TmpDir(PathBuf);
impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn tempdir() -> std::io::Result<TmpDir> {
    use std::os::unix::fs::DirBuilderExt;
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let p = std::env::temp_dir().join(format!("manuk-osdec-{}-{n}-{t:x}", std::process::id()));
    std::fs::DirBuilder::new().mode(0o700).create(&p)?;
    Ok(TmpDir(p))
}

#[cfg(target_os = "linux")]
mod sys {
    use super::*;

    const CREATE: libc::c_long = 444;
    const ADD: libc::c_long = 445;
    const RESTRICT: libc::c_long = 446;
    const EXECUTE: u64 = 1 << 0;
    const READ_FILE: u64 = 1 << 2;
    const READ_DIR: u64 = 1 << 3;
    const HANDLED_FS: u64 = 0x1FFF; // ABI1 set: execute..make_sym (all writes handled, none granted)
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

    /// Read-only roots for the dynamic loader, ffmpeg's libraries and its cpu probing.
    const READ_ROOTS: &[&str] = &[
        "/usr",
        "/lib",
        "/lib64",
        "/lib32",
        "/etc/ld.so.cache",
        "/etc/ld.so.preload",
        "/proc/self",
        "/proc/cpuinfo",
        "/sys/devices/system/cpu",
        "/dev/null",
        "/dev/urandom",
    ];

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

    /// Syscalls the decoder child never needs. EPERM, not KILL, so ffmpeg reports an error.
    pub fn denied() -> Vec<i64> {
        let mut v: Vec<i64> = vec![
            libc::SYS_socket,
            libc::SYS_socketpair,
            libc::SYS_connect,
            libc::SYS_bind,
            libc::SYS_listen,
            libc::SYS_accept,
            libc::SYS_accept4,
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
            libc::SYS_pidfd_getfd,
            libc::SYS_kcmp,
            libc::SYS_reboot,
            libc::SYS_swapon,
            libc::SYS_swapoff,
            libc::SYS_fanotify_init,
        ];
        v.sort();
        v.dedup();
        v
    }

    fn filter() -> Vec<SockFilter> {
        let ins = |code, jt, jf, k| SockFilter { code, jt, jf, k };
        let mut p = vec![
            ins(BPF_LD_W_ABS, 0, 0, 4), // seccomp_data.arch
            ins(BPF_JEQ_K, 1, 0, AUDIT_ARCH),
            ins(BPF_RET_K, 0, 0, RET_KILL_PROCESS),
            ins(BPF_LD_W_ABS, 0, 0, 0), // seccomp_data.nr
        ];
        for nr in denied() {
            p.push(ins(BPF_JEQ_K, 0, 1, nr as u32));
            p.push(ins(BPF_RET_K, 0, 0, RET_ERRNO | libc::EPERM as u32));
        }
        p.push(ins(BPF_RET_K, 0, 0, RET_ALLOW));
        p
    }

    fn add(ruleset: i32, path: &Path, access: u64) {
        let Ok(c) = CString::new(path.as_os_str().as_bytes()) else {
            return;
        };
        let fd = unsafe { libc::open(c.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
        if fd < 0 {
            return; // missing optional root
        }
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        let is_dir = unsafe { libc::fstat(fd, &mut st) } == 0
            && (st.st_mode & libc::S_IFMT) == libc::S_IFDIR;
        let rule = PathBeneath {
            allowed: if is_dir {
                access
            } else {
                access & (EXECUTE | READ_FILE)
            },
            fd,
        };
        unsafe { libc::syscall(ADD, ruleset, 1, &rule as *const _, 0) };
        unsafe { libc::close(fd) };
    }

    /// The ELF interpreter of `bin` (PT_INTERP), canonicalized.
    fn interp(bin: &Path) -> Option<PathBuf> {
        let b = std::fs::read(bin).ok()?;
        if b.len() < 64 || &b[..4] != b"\x7fELF" || b[4] != 2 {
            return None;
        }
        let u64_at = |o: usize| -> Option<u64> {
            Some(u64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?))
        };
        let u16_at = |o: usize| -> Option<u16> {
            Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
        };
        let (phoff, phentsize, phnum) = (
            u64_at(0x20)? as usize,
            u16_at(0x36)? as usize,
            u16_at(0x38)? as usize,
        );
        for i in 0..phnum {
            let ph = phoff + i * phentsize;
            if u32::from_le_bytes(b.get(ph..ph + 4)?.try_into().ok()?) == 3 {
                let (off, sz) = (u64_at(ph + 8)? as usize, u64_at(ph + 32)? as usize);
                let s = b.get(off..off + sz)?;
                let s = std::str::from_utf8(s.split(|&c| c == 0).next()?).ok()?;
                return std::fs::canonicalize(s).ok();
            }
        }
        None
    }

    pub struct Prepared {
        ruleset: i32,
        filter: std::sync::Arc<Vec<SockFilter>>,
        confine: Confine,
    }
    // SAFETY: the filter is immutable after construction; raw pointers inside are into the Vec's own buffer.
    unsafe impl Send for Prepared {}
    unsafe impl Sync for Prepared {}

    pub struct ForChild {
        ruleset: i32,
        filter: std::sync::Arc<Vec<SockFilter>>,
        confine: Confine,
    }
    unsafe impl Send for ForChild {}
    unsafe impl Sync for ForChild {}

    impl Prepared {
        pub fn new(prog: &Path, indir: &Path, confine: Confine) -> std::io::Result<Self> {
            let mut ruleset = -1;
            if confine.landlock {
                let abi = unsafe { libc::syscall(CREATE, std::ptr::null::<Attr>(), 0, 1u32) };
                if abi < 1 {
                    return Err(std::io::Error::other("landlock unavailable"));
                }
                let attr = Attr {
                    fs: HANDLED_FS,
                    net: if abi >= 4 { NET_BIND | NET_CONNECT } else { 0 },
                };
                let size = if abi >= 4 {
                    std::mem::size_of::<Attr>()
                } else {
                    std::mem::size_of::<u64>()
                };
                ruleset = unsafe { libc::syscall(CREATE, &attr as *const _, size, 0) } as i32;
                if ruleset < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                for r in READ_ROOTS {
                    add(ruleset, Path::new(r), READ_FILE | READ_DIR);
                }
                add(ruleset, indir, READ_FILE | READ_DIR);
                add(ruleset, prog, EXECUTE | READ_FILE);
                if let Some(i) = interp(prog) {
                    add(ruleset, &i, EXECUTE | READ_FILE);
                }
            }
            Ok(Prepared {
                ruleset,
                filter: std::sync::Arc::new(filter()),
                confine,
            })
        }
        pub fn for_child(&self) -> ForChild {
            ForChild {
                ruleset: self.ruleset,
                filter: self.filter.clone(),
                confine: self.confine,
            }
        }
    }
    impl Drop for Prepared {
        fn drop(&mut self) {
            if self.ruleset >= 0 {
                unsafe { libc::close(self.ruleset) };
            }
        }
    }

    impl ForChild {
        /// Runs in the forked child before execve: raw syscalls only.
        pub fn apply(&self) -> std::io::Result<()> {
            let err = || Err(std::io::Error::last_os_error());
            let lim = |r, v: u64| {
                let l = libc::rlimit {
                    rlim_cur: v,
                    rlim_max: v,
                };
                unsafe { libc::setrlimit(r, &l) }
            };
            if lim(libc::RLIMIT_CPU, CPU_SECS) != 0
                || lim(libc::RLIMIT_AS, MAX_AS) != 0
                || lim(libc::RLIMIT_FSIZE, 0) != 0
                || lim(libc::RLIMIT_CORE, 0) != 0
                || lim(libc::RLIMIT_NOFILE, 64) != 0
            {
                return err();
            }
            if unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } != 0 {
                return err();
            }
            if self.confine.landlock && unsafe { libc::syscall(RESTRICT, self.ruleset, 0) } != 0 {
                return err();
            }
            if self.confine.seccomp {
                let prog = SockFprog {
                    len: self.filter.len() as u16,
                    filter: self.filter.as_ptr(),
                };
                // SECCOMP_SET_MODE_FILTER = 1, no flags (single-threaded child).
                if unsafe { libc::syscall(libc::SYS_seccomp, 1, 0u64, &prog as *const _) } != 0 {
                    return err();
                }
            }
            Ok(())
        }
    }
}
