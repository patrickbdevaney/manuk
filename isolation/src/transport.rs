//! The broker-renderer byte stream: two one-way ends per side, and the spawn that hands the child its pair.
//!
//! Unix: one socket pair; the child's end is inherited at fd 3. Windows: two anonymous pipes; the child inherits one
//! end of each and is told the handle values on its command line (`--broker-pipe=<read>,<write>`).

#[cfg(unix)]
pub use unix::*;
#[cfg(windows)]
pub use windows::*;

#[cfg(unix)]
mod unix {
    use std::io;
    use std::os::unix::io::{AsRawFd, FromRawFd};
    use std::os::unix::net::UnixStream;
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command};
    use std::time::Duration;

    pub type RecvEnd = UnixStream;
    pub type SendEnd = UnixStream;

    /// Spawn `cmd` holding the other side of the stream returned here.
    pub fn spawn(cmd: &mut Command) -> io::Result<(Child, RecvEnd, SendEnd)> {
        let (broker_end, child_end) = UnixStream::pair()?;
        let cfd = child_end.as_raw_fd();
        unsafe {
            cmd.pre_exec(move || {
                // Put the socket at fd 3 (dup2 clears CLOEXEC on the new fd); every other fd is CLOEXEC in Rust.
                // `dup2(3, 3)` would leave CLOEXEC set and exec would close the socket: clear it instead.
                let rc = if cfd == 3 {
                    libc::fcntl(3, libc::F_SETFD, 0)
                } else {
                    libc::dup2(cfd, 3)
                };
                if rc < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = cmd.spawn()?;
        drop(child_end);
        let send = broker_end.try_clone()?;
        Ok((child, broker_end, send))
    }

    /// In the renderer: the inherited ends. Call once.
    pub fn inherited() -> io::Result<(RecvEnd, SendEnd)> {
        // SAFETY: the broker hands this process exactly one socket, at fd 3.
        let sock = unsafe { UnixStream::from_raw_fd(3) };
        Ok((sock.try_clone()?, sock))
    }

    pub fn set_timeouts(r: &RecvEnd, w: &SendEnd, d: Option<Duration>) {
        let _ = r.set_read_timeout(d);
        let _ = w.set_write_timeout(d);
    }

    /// `false` when `wait` passed with nothing to read. Readable, closed or a real error all answer `true`: the read
    /// reports which.
    pub fn wait_readable(r: &RecvEnd, wait: Duration) -> bool {
        let mut fd = libc::pollfd {
            fd: r.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let ms = wait.as_millis().clamp(1, i32::MAX as u128) as i32;
        let n = unsafe { libc::poll(&mut fd, 1, ms) };
        n > 0 || (n < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted)
    }
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;
    use std::fs::File;
    use std::io::{self, Read, Write};
    use std::os::windows::io::{AsRawHandle, FromRawHandle, RawHandle};
    use std::process::{Child, Command};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    const HANDLE_FLAG_INHERIT: u32 = 1;
    const PIPE_WAIT: u32 = 0;
    const PIPE_NOWAIT: u32 = 1;
    const ARG: &str = "--broker-pipe=";
    /// Buffer of each pipe, and the most a bounded write hands over at once (it must fit the buffer).
    const BUFFER: u32 = 64 * 1024;
    const CHUNK: usize = 4096;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreatePipe(
            read: *mut RawHandle,
            write: *mut RawHandle,
            attributes: *const c_void,
            size: u32,
        ) -> i32;
        fn SetHandleInformation(handle: RawHandle, mask: u32, flags: u32) -> i32;
        fn SetNamedPipeHandleState(
            pipe: RawHandle,
            mode: *const u32,
            max_collection: *const u32,
            collect_timeout: *const u32,
        ) -> i32;
        fn PeekNamedPipe(
            pipe: RawHandle,
            buffer: *mut c_void,
            size: u32,
            read: *mut u32,
            available: *mut u32,
            left: *mut u32,
        ) -> i32;
    }

    /// A pipe end and its deadline in milliseconds (0 = none). Pipes have no timeouts of their own, so the deadline
    /// means what a socket's does on Unix: one read or write that makes no progress for that long fails `TimedOut`.
    pub struct RecvEnd {
        f: File,
        ms: AtomicU64,
    }
    pub struct SendEnd {
        f: File,
        ms: AtomicU64,
    }

    fn millis(d: Option<Duration>) -> u64 {
        d.map_or(0, |d| d.as_millis().clamp(1, u64::MAX as u128) as u64)
    }

    fn bound(ms: &AtomicU64) -> Option<Duration> {
        Some(ms.load(Ordering::Relaxed))
            .filter(|&ms| ms > 0)
            .map(Duration::from_millis)
    }

    impl Read for RecvEnd {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            // A pipe read returns what is there, so only the wait for something needs bounding.
            if bound(&self.ms).is_some_and(|d| !wait_readable(self, d)) {
                return Err(io::ErrorKind::TimedOut.into());
            }
            self.f.read(buf)
        }
    }

    impl Write for SendEnd {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let Some(d) = bound(&self.ms) else {
                return self.f.write(buf);
            };
            // The handle is non-blocking here: a full pipe takes 0 bytes instead of holding the thread.
            let chunk = &buf[..buf.len().min(CHUNK)];
            let started = Instant::now();
            loop {
                let n = self.f.write(chunk)?;
                if n > 0 || chunk.is_empty() {
                    return Ok(n);
                }
                let waited = started.elapsed();
                if waited >= d {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                // A draining reader frees room within microseconds; only a stalled one is worth sleeping on.
                if waited < Duration::from_millis(2) {
                    std::thread::yield_now();
                } else {
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
        }

        fn flush(&mut self) -> io::Result<()> {
            // `FlushFileBuffers` on a pipe waits for the reader; `File::flush` does not call it.
            self.f.flush()
        }
    }

    fn check(ok: i32) -> io::Result<()> {
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    /// `(read end, write end)`, neither inheritable.
    fn pipe() -> io::Result<(File, File)> {
        let mut r: RawHandle = std::ptr::null_mut();
        let mut w: RawHandle = std::ptr::null_mut();
        check(unsafe { CreatePipe(&mut r, &mut w, std::ptr::null(), BUFFER) })?;
        // SAFETY: CreatePipe succeeded, so both handles are open and owned here.
        Ok(unsafe { (File::from_raw_handle(r), File::from_raw_handle(w)) })
    }

    fn set_inherit(f: &File, on: bool) -> io::Result<()> {
        let flags = if on { HANDLE_FLAG_INHERIT } else { 0 };
        check(unsafe { SetHandleInformation(f.as_raw_handle(), HANDLE_FLAG_INHERIT, flags) })
    }

    /// Spawn `cmd` holding the other side of the stream returned here.
    pub fn spawn(cmd: &mut Command) -> io::Result<(Child, RecvEnd, SendEnd)> {
        // Every inheritable handle goes to whichever child is created next. Held from marking to closing, this stops
        // one renderer inheriting another's ends (which would keep the pipe open after its owner died: no EOF).
        static SPAWN: Mutex<()> = Mutex::new(());
        let _one = SPAWN.lock().unwrap_or_else(|e| e.into_inner());
        let (child_reads, broker_writes) = pipe()?;
        let (broker_reads, child_writes) = pipe()?;
        set_inherit(&child_reads, true)?;
        set_inherit(&child_writes, true)?;
        cmd.arg(format!(
            "{ARG}{},{}",
            child_reads.as_raw_handle() as usize,
            child_writes.as_raw_handle() as usize
        ));
        let child = cmd.spawn()?;
        // The child has its copies; ours are closed on return (before the lock: locals drop in reverse order).
        Ok((child, recv_end(broker_reads), send_end(broker_writes)))
    }

    /// In the renderer: the inherited ends. Call once.
    pub fn inherited() -> io::Result<(RecvEnd, SendEnd)> {
        let bad = || io::Error::new(io::ErrorKind::InvalidInput, "no broker pipe handles");
        let arg = std::env::args()
            .find_map(|a| a.strip_prefix(ARG).map(str::to_string))
            .ok_or_else(bad)?;
        let (r, w) = arg.split_once(',').ok_or_else(bad)?;
        let handle = |s: &str| s.parse::<usize>().map_err(|_| bad());
        // SAFETY: the broker made these two handles inheritable for this process and named them here.
        let (r, w) = unsafe {
            (
                File::from_raw_handle(handle(r)? as RawHandle),
                File::from_raw_handle(handle(w)? as RawHandle),
            )
        };
        // Nothing this process starts gets them. This also fails on a handle that was never handed over.
        set_inherit(&r, false)?;
        set_inherit(&w, false)?;
        Ok((recv_end(r), send_end(w)))
    }

    fn recv_end(f: File) -> RecvEnd {
        RecvEnd {
            f,
            ms: AtomicU64::new(0),
        }
    }

    fn send_end(f: File) -> SendEnd {
        SendEnd {
            f,
            ms: AtomicU64::new(0),
        }
    }

    pub fn set_timeouts(r: &RecvEnd, w: &SendEnd, d: Option<Duration>) {
        let ms = millis(d);
        r.ms.store(ms, Ordering::Relaxed);
        w.ms.store(ms, Ordering::Relaxed);
        let mode = if ms > 0 { PIPE_NOWAIT } else { PIPE_WAIT };
        // SAFETY: `w` is an open pipe end (an anonymous pipe is a named pipe underneath); `mode` outlives the call.
        unsafe {
            SetNamedPipeHandleState(
                w.f.as_raw_handle(),
                &mode,
                std::ptr::null(),
                std::ptr::null(),
            )
        };
    }

    /// `false` when `wait` passed with nothing to read. Readable or broken both answer `true`.
    pub fn wait_readable(r: &RecvEnd, wait: Duration) -> bool {
        let started = Instant::now();
        loop {
            let mut available = 0u32;
            let ok = unsafe {
                PeekNamedPipe(
                    r.f.as_raw_handle(),
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    &mut available,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 || available > 0 {
                return true;
            }
            if started.elapsed() >= wait {
                return false;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}
