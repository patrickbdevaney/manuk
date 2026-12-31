// FL.P1.15: the allocator A/B arms (bench/conc/fl_p1_15_ab.py). The mallopt bounds below still apply to C/C++ code.
#[cfg(all(feature = "alloc-mimalloc", feature = "alloc-jemalloc"))]
compile_error!("alloc-mimalloc and alloc-jemalloc are exclusive");
#[cfg(feature = "alloc-mimalloc")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;
#[cfg(all(feature = "alloc-jemalloc", not(feature = "alloc-mimalloc")))]
#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;
/// Fast decay: freed pages go back to the kernel at once; 2 arenas, as the glibc arm has.
#[cfg(feature = "alloc-jemalloc")]
#[export_name = "_rjem_malloc_conf"]
pub static MALLOC_CONF: &[u8] = b"narenas:2,dirty_decay_ms:0,muzzy_decay_ms:0\0"; // a fat pointer: jemalloc reads its first word as `const char *`

/// DASH.MEM.1.b: stop glibc holding freed image rasters. Each decode runs on a blocking-pool thread, and a
/// per-thread arena keeps every freed 25-45 MB raster resident: measured on dashdish-5, the same page peaked
/// at ~2.9 GB with default malloc and ~1.2 GB with big blocks mmapped (returned on free) and 2 arenas.
/// `MANUK_MEM_BOUND=0` switches this and the pixel cap off (the mutant arm of the gate).
#[cfg(target_os = "linux")]
fn bound_allocator() {
    if std::env::var("MANUK_MEM_BOUND").as_deref() == Ok("0") {
        return;
    }
    // SAFETY: mallopt only sets allocator parameters; called before any thread is spawned.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 256 * 1024);
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }
}

fn main() -> anyhow::Result<()> {
    #[cfg(target_os = "linux")]
    bound_allocator();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--zygote-after-load") {
        // R3.4.a: the page is loaded in this process and every session is forked from it, so the whole
        // run is on one big-stack thread (the engine recurses deeply, and it is thread-affine); the
        // leader parks in `join` and is not copied into children.
        let h = std::thread::Builder::new()
            .name("manuk-main".into())
            .stack_size(256 * 1024 * 1024)
            .spawn(move || -> anyhow::Result<()> {
                // A forked session (zygote child) runs this thread alone; its leader was never copied, and the
                // SpiderMonkey helper threads it restarted never exit. Returning here leaves a defunct leader
                // that init cannot reap (96 `manuk-main` zombies on the bench box), so the process exits here.
                let r = real_main(args);
                let _ = std::io::Write::flush(&mut std::io::stdout());
                std::process::exit(match r {
                    Ok(()) => 0,
                    Err(e) => {
                        eprintln!("Error: {e:?}");
                        1
                    }
                })
            })?;
        return h
            .join()
            .map_err(|_| anyhow::anyhow!("main thread panicked"))?;
    }
    real_main(args)
}

fn real_main(mut args: Vec<String>) -> anyhow::Result<()> {
    // `MANUK_LAYOUT_PROFILE=1` logs `LAYOUT PHASES` through `tracing`; without a subscriber it goes nowhere.
    if std::env::var_os("MANUK_LAYOUT_PROFILE").is_some() {
        let _ = tracing_subscriber::fmt()
            .with_writer(std::io::stderr)
            .with_ansi(false)
            .try_init();
    }
    if args.first().map(String::as_str) == Some("--secret-broker") {
        return manuk_net::secrets::broker_main();
    }
    if args.first().map(String::as_str) == Some("--confine-selftest") {
        return manuk_mcp::confine::selftest(&args[1..]);
    }
    // W7.P3.b: the agent server defaults to the lean profile (40-task suite 119/120 pass either way, injection followed 0,
    // see docs/sprint/w7/p3b/). `MANUK_AGENT_PROFILE=full` or `--agent-profile=full` (parsed next, so it wins) restores full.
    if std::env::var_os("MANUK_AGENT_PROFILE").is_none() {
        manuk_net::lean::set(true);
    }
    // W4.E2.d: `--agent-profile=lean|full` selects the agent profile without the env var. Absent,
    // the env var (MANUK_AGENT_PROFILE) decides as before. Parsed before the zygote fork so children inherit it.
    if let Some(i) = args.iter().position(|a| a.starts_with("--agent-profile")) {
        let v = match args[i].strip_prefix("--agent-profile=") {
            Some(v) => v.to_string(),
            None => {
                eprintln!("manuk-mcp: --agent-profile takes `=lean` or `=full`");
                std::process::exit(2);
            }
        };
        args.remove(i);
        match v.as_str() {
            "lean" => manuk_net::lean::set(true),
            "full" => manuk_net::lean::set(false),
            other => {
                eprintln!("manuk-mcp: unknown --agent-profile `{other}` (lean|full)");
                std::process::exit(2);
            }
        }
    }
    // W4.E3.b: `--http-cache-dir <dir>` is the flag form of MANUK_HTTP_CACHE_DIR (the HTTP cache and the
    // stencil cache both read it). Set before the zygote fork, so each forked session inherits it.
    if let Some(i) = args.iter().position(|a| a == "--http-cache-dir") {
        anyhow::ensure!(i + 1 < args.len(), "--http-cache-dir needs a directory");
        let dir = args.remove(i + 1);
        args.remove(i);
        std::env::set_var("MANUK_HTTP_CACHE_DIR", dir);
    }
    // W3.19: Web Bot Auth. `--agent-key <jwk file|json>` + `--signature-agent <url>` sign every request
    // either backend makes; `--print-key-directory` writes the JWKS the operator hosts, then exits.
    // Set before the zygote fork, so each forked session inherits the identity.
    let take = |args: &mut Vec<String>, flag: &str| -> anyhow::Result<Option<String>> {
        match args.iter().position(|a| a == flag) {
            Some(i) => {
                anyhow::ensure!(i + 1 < args.len(), "{flag} needs a value");
                let v = args.remove(i + 1);
                args.remove(i);
                Ok(Some(v))
            }
            None => Ok(None),
        }
    };
    let (key, agent) = (
        take(&mut args, "--agent-key")?,
        take(&mut args, "--signature-agent")?,
    );
    let print_dir = args
        .iter()
        .position(|a| a == "--print-key-directory")
        .map(|i| args.remove(i))
        .is_some();
    // PQC.4.a: `--botauth-mint-root <file>` writes a fresh SLH-DSA root secret (base64url, 0600) and prints its
    // public key; `--botauth-root <file>` makes `--print-key-directory` certify the hybrid key with that root.
    if let Some(f) = take(&mut args, "--botauth-mint-root")? {
        use base64::Engine as _;
        use std::io::Write as _;
        let root = manuk_net::pqsig::RootKey::generate();
        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        o.open(&f)?
            .write_all(b64.encode(root.to_bytes()).as_bytes())?;
        println!("{}", b64.encode(root.public()));
        return Ok(());
    }
    let root_file = take(&mut args, "--botauth-root")?;
    match (key, agent) {
        (Some(k), Some(a)) => {
            manuk_net::botauth::configure(&k, &a)?;
            if print_dir {
                let root = match root_file {
                    Some(f) => {
                        use base64::Engine as _;
                        let t = std::fs::read_to_string(&f)?;
                        let b =
                            base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(t.trim())?;
                        Some(manuk_net::pqsig::RootKey::from_bytes(&b)?)
                    }
                    None => None,
                };
                anyhow::ensure!(
                    root.is_none() || manuk_net::botauth::hybrid_public().is_some(),
                    "--botauth-root needs MANUK_BOTAUTH_HYBRID=1"
                );
                println!(
                    "{}",
                    manuk_net::botauth::key_directory_certified(root.as_ref())?.unwrap_or_default()
                );
                return Ok(());
            }
        }
        (None, None) => anyhow::ensure!(
            !print_dir,
            "--print-key-directory needs --agent-key and --signature-agent"
        ),
        _ => anyhow::bail!("--agent-key and --signature-agent go together"),
    }
    // DASH.MEM.1.b: one decoded image holds at most 1080p of pixels in the agent server (MANUK_IMG_MAX_PX overrides; 0 = off).
    if std::env::var("MANUK_MEM_BOUND").as_deref() != Ok("0") {
        manuk_net::lean::set_decode_cap_px(2_073_600);
    }
    eprintln!(
        "manuk-mcp: agent profile={}",
        if manuk_net::lean::enabled() {
            "lean"
        } else {
            "full"
        }
    );
    // W4.E4: `--zygote <socket>` serves a warmed pre-forked process pool; each connection becomes
    // one ordinary stdio session (the socket is its stdin/stdout) in a fresh forked child.
    if let Some(i) = args.iter().position(|a| a == "--zygote") {
        anyhow::ensure!(i + 1 < args.len(), "--zygote needs a socket path");
        let sock = std::path::PathBuf::from(args.remove(i + 1));
        args.remove(i);
        #[cfg(unix)]
        manuk_mcp::zygote::serve(&sock)?;
        #[cfg(not(unix))]
        anyhow::bail!(
            "--zygote needs fork(), which this platform lacks ({})",
            sock.display()
        );
    }
    let grants = match manuk_mcp::policy::parse_grants(&mut args) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("manuk-mcp: {e}");
            std::process::exit(2);
        }
    };
    // W3.8: the Download capability. Without it a download writes nothing anywhere.
    if let Some(i) = args.iter().position(|a| a == "--download-dir") {
        anyhow::ensure!(i + 1 < args.len(), "--download-dir needs a directory");
        manuk_mcp::downloads::grant(std::path::PathBuf::from(args.remove(i + 1)))?;
        args.remove(i);
    }
    if let Some(i) = args.iter().position(|a| a == "--unsafe-no-sandbox") {
        args.remove(i);
        manuk_mcp::cdp::allow_unsafe_no_sandbox();
    }
    // W7.A0.a: the in-process engine is the default backend again (AGENT-BAR.md D1-D4 met at HEAD, see
    // docs/sprint/w7/AGENT-SCORECARD.md); Chrome (cdp-layer) is opt-in via `--backend chrome`.
    // Precedence: the flag, then MANUK_BACKEND, then the engine.
    let mut backend = std::env::var("MANUK_BACKEND").unwrap_or_else(|_| "engine".into());
    if let Some(i) = args.iter().position(|a| a == "--backend") {
        anyhow::ensure!(i + 1 < args.len(), "--backend takes `chrome` or `engine`");
        backend = args.remove(i + 1);
        args.remove(i);
    }
    anyhow::ensure!(
        backend == "chrome" || backend == "engine",
        "--backend takes `chrome` or `engine`, got `{backend}`"
    );
    if backend == "chrome" {
        return manuk_mcp::server::run_stdio_chrome(1280, 800, grants);
    }
    manuk_mcp::server::set_backend_name("engine");
    let before = args.len();
    args.retain(|a| a != "--deterministic");
    if args.len() != before {
        manuk_js::determinism::enable();
    }
    for (flag, rec) in [("--record=", true), ("--replay=", false)] {
        if let Some(i) = args.iter().position(|a| a.starts_with(flag)) {
            let d = args.remove(i)[flag.len()..].to_string();
            if rec {
                manuk_net::replay::record_to(std::path::Path::new(&d));
            } else {
                manuk_net::replay::replay_from(std::path::Path::new(&d));
            }
        }
    }
    let before = args.len();
    args.retain(|a| a != "--no-confine");
    let confine = args.len() == before;
    // `--allow-write <dir>`: operator-granted extra writable dirs (e.g. where `storage_state export`
    // may put files). Everything outside the cache dir, the profile and these is read-only.
    let mut allow_write = Vec::new();
    while let Some(i) = args.iter().position(|a| a == "--allow-write") {
        anyhow::ensure!(i + 1 < args.len(), "--allow-write needs a directory");
        allow_write.push(std::path::PathBuf::from(args.remove(i + 1)));
        args.remove(i);
    }
    // Agent mode runs untrusted pages: baseline JIT tiers only, Ion/wasm-JIT off; `--jitless` = none.
    manuk_mcp::confine::set_jit_mode(&mut args);
    manuk_mcp::server::load_handoff_script()?;
    // R3.4.a: `--zygote-after-load <socket> <url>`: load the page here, quiesce, fork one session per
    // connection. Everything above (profile, JIT mode, determinism, handoff script) is already set
    // so the children inherit it; confinement below is applied in each single-threaded child BEFORE
    // its helper threads restart, so they inherit it too.
    #[cfg(unix)]
    let mut preloaded = None;
    if let Some(i) = args.iter().position(|a| a == "--zygote-after-load") {
        anyhow::ensure!(
            i + 2 < args.len(),
            "--zygote-after-load needs a socket path and a URL"
        );
        let url = args.remove(i + 2);
        let sock = std::path::PathBuf::from(args.remove(i + 1));
        args.remove(i);
        #[cfg(unix)]
        {
            preloaded = Some(manuk_mcp::zygote::serve_after_load(&sock, &url, 1280, 800)?);
        }
        #[cfg(not(unix))]
        anyhow::bail!(
            "--zygote-after-load needs fork(), which this platform lacks ({url}, {})",
            sock.display()
        );
    }
    let opts = manuk_mcp::isolation::Options::parse(args)?;
    let _held = manuk_mcp::isolation::apply(&opts)?;
    // W3.16.a.a: before landlock closes exec, start the unconfined secret-provider broker (only if names are listed).
    manuk_net::secrets::start_broker()?;
    if confine {
        let cache = manuk_mcp::confine::cache_dir();
        let mut g = manuk_mcp::confine::Grants::default();
        g.write.push(cache);
        g.write.extend(allow_write);
        // FL.A1.c: the engine saves a download into the directory the operator granted for it (and only there).
        g.write
            .extend(manuk_mcp::downloads::granted().map(|d| d.to_path_buf()));
        g.write.extend(opts.profile.clone());
        // The action log directory is an explicit operator choice (server.rs reads the same var).
        g.write
            .extend(std::env::var_os("MANUK_ACTLOG_DIR").map(std::path::PathBuf::from));
        // The HTTP cache (and the stencil cache under it) is an operator choice too (W4.E3.b): without this
        // grant, a confined process silently fails every disk write and the warm visit is never warm.
        g.write
            .extend(std::env::var_os("MANUK_HTTP_CACHE_DIR").map(std::path::PathBuf::from));
        g.read.extend(opts.storage_state.clone());
        g.read.extend(std::env::current_dir().ok());
        // FL.S1.b.a: the isolated broker may execute its renderer and the loader that starts it, nothing else by path.
        if manuk_mcp::isolated::requested() {
            g.exec.extend([
                std::env::current_exe()?.with_file_name("manuk-renderer"),
                "/lib64/ld-linux-x86-64.so.2".into(),
                "/lib/ld-linux-aarch64.so.1".into(),
            ]);
        }
        if let manuk_mcp::confine::Outcome::Unsupported(why) = manuk_mcp::confine::confine(&g) {
            eprintln!("manuk-mcp: WARNING: OS confinement unavailable ({why}); running unconfined");
        }
    }
    #[cfg(unix)]
    let r = match preloaded {
        None if manuk_mcp::isolated::requested() => {
            manuk_mcp::server::run_stdio_isolated(1280, 800, grants)
        }
        Some(p) => manuk_mcp::server::run_stdio_preloaded(p.wake(), 1280, 800, grants),
        None => manuk_mcp::server::run_stdio(1280, 800, grants),
    };
    #[cfg(not(unix))]
    let r = manuk_mcp::server::run_stdio(1280, 800, grants);
    // W4.E2.d: the session's subresource accounting, on stderr at exit (the gate reads it).
    eprintln!(
        "manuk-mcp: profile={} wire_bytes={} blocked={}",
        if manuk_net::lean::enabled() {
            "lean"
        } else {
            "full"
        },
        manuk_net::lean::WIRE_BYTES.load(std::sync::atomic::Ordering::Relaxed),
        manuk_net::lean::BLOCKED.load(std::sync::atomic::Ordering::Relaxed)
    );
    // W4.E3.b.b: SpiderMonkey's static destructors (MutexImpl::~MutexImpl) abort on a still-held mutex while
    // helper threads run, so a normal return segfaults at exit. Flush and leave without running them.
    #[cfg(unix)]
    {
        let _ = std::io::Write::flush(&mut std::io::stdout());
        let _ = std::io::Write::flush(&mut std::io::stderr());
        let code = match &r {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("Error: {e:?}");
                1
            }
        };
        unsafe { libc::_exit(code) }
    }
    #[cfg(not(unix))]
    r
}
