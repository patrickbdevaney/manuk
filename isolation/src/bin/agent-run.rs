//! `agent-run` — drive the headless agentic browser with a **single** API key.
//!
//! This is the committed runner — the one anyone who clones the repository can actually run.
//!
//! Usage:
//!   agent-run [--replay <file>] "<task>" <start-url>
//!
//! `MANUK_ISOLATE=1` runs the page in a sandboxed `manuk-renderer` (next to this binary); the model call, the
//! grant check and the Action-Guard stay in this process. `--replay <file>` answers from recorded replies (one
//! raw model reply per line) instead of calling a model.
//!
//! Reads the provider credential from the environment (or a local `.env`) and
//! `GROQ_MODEL` (default `qwen/qwen3.6-27b`).

use anyhow::{bail, Context, Result};
use manuk_agent::{env, groq, run_task, AgentConfig, InferenceBackend, LoopBrowser};
use manuk_isolation::{agent_isolate_requested, AgentBackend, NetFetcher};

fn main() -> Result<()> {
    // Untrusted pages: jitless engine + landlock, applied before the runtime spawns any thread.
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--confine-selftest") {
        return manuk_agent::confine::selftest(&args[1..]);
    }
    let jitless = args.iter().any(|a| a == "--jitless");
    let mut grants = manuk_agent::confine::Grants::default();
    let renderer = std::env::current_exe()?.with_file_name("manuk-renderer");
    if agent_isolate_requested() {
        // The broker may execute its renderer and the dynamic loader that starts it, nothing else by path.
        // (A loader can be asked to run other readable programs, so this is weaker than the in-process
        // runner's no-exec; the page's own script is in the renderer, which forbids `execve` outright.)
        grants.exec = [
            renderer.clone(),
            "/lib64/ld-linux-x86-64.so.2".into(),
            "/lib/ld-linux-aarch64.so.1".into(),
        ]
        .into();
    }
    manuk_agent::confine::harden_process(&mut args, grants);
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(run(args, renderer, jitless))
}

async fn run(mut args: Vec<String>, renderer: std::path::PathBuf, jitless: bool) -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .init();

    env::load_dotenv();

    let replay = match args.iter().position(|a| a == "--replay") {
        Some(i) if i + 1 < args.len() => {
            let file = args.remove(i + 1);
            args.remove(i);
            Some(file)
        }
        Some(_) => bail!("--replay needs a file"),
        None => None,
    };
    if args.len() < 2 {
        bail!("usage: agent-run [--replay <file>] \"<task>\" <start-url>");
    }
    let task = &args[0];
    let start_url = &args[1];

    let backend: Box<dyn InferenceBackend> = match replay {
        Some(file) => {
            let src = std::fs::read_to_string(&file).with_context(|| format!("reading {file}"))?;
            Box::new(manuk_agent::replay::ReplayBackend::new(
                src.lines()
                    .filter(|l| !l.trim().is_empty())
                    .map(str::to_string)
                    .collect(),
            ))
        }
        None => {
            let key = env::single_key()
                .context("no API key: set GROQ_API_KEY (in the environment or .env)")?;
            Box::new(groq::groq(key))
        }
    };
    println!("backend: {}", backend.name());

    let mut browser = AgentBackend::from_env(renderer, Box::new(NetFetcher), 1024, 768);
    match &mut browser {
        AgentBackend::InProcess(b) => {
            println!("browser: in-process");
            if !b.has_fonts() {
                eprintln!("warning: no system fonts; screenshots will have no text");
            }
        }
        AgentBackend::Isolated(a) => {
            println!("browser: isolated");
            if jitless {
                a.renderer_args.push("--jitless");
            }
        }
    }
    LoopBrowser::navigate(&mut browser, start_url)
        .await
        .with_context(|| format!("loading start URL {start_url}"))?;

    let cfg = AgentConfig::default();
    let outcome = run_task(&mut browser, backend.as_ref(), task, &cfg).await?;

    println!("\n--- transcript ({} steps) ---", outcome.steps);
    for line in &outcome.transcript {
        println!("{line}");
    }
    println!("\n--- answer ---");
    match &outcome.answer {
        Some(a) => println!("{a}"),
        None => println!("(no answer within {} steps)", cfg.max_steps),
    }
    Ok(())
}
