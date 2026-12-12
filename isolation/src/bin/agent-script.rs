//! `agent-script <task.json> <start-url>` — run a scripted agent task (a JSON array of `AgentReq`; the literal
//! `{START}` in a url is the start url) on whichever backend `MANUK_ISOLATE` selects, via `AgentBackend::from_env`.
//! Prints `backend: isolated|in-process`, then one `step N: <reply>` per request, then `final: <last Snapshot text>`.
//! The model-driven `agent-run` loop is still bound to the concrete in-process `AgentBrowser` (see W7.S6.a.b.a.a).
use manuk_isolation::proto::{AgentReply, AgentReq};
use manuk_isolation::{AgentBackend, NetFetcher};

/// The isolated backend blocks on the broker's own runtime and never pends; one poll with a no-op waker drives it.
fn poll_now<T>(f: impl std::future::Future<Output = T>) -> T {
    use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};
    fn raw() -> RawWaker {
        fn no(_: *const ()) {}
        fn cl(_: *const ()) -> RawWaker {
            raw()
        }
        static VT: RawWakerVTable = RawWakerVTable::new(cl, no, no, no);
        RawWaker::new(std::ptr::null(), &VT)
    }
    let w = unsafe { Waker::from_raw(raw()) };
    let mut f = Box::pin(f);
    match f.as_mut().poll(&mut Context::from_waker(&w)) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("isolated backend pended"),
    }
}

async fn run(b: &mut AgentBackend, reqs: Vec<AgentReq>) -> Result<(), String> {
    let mut last_snapshot = String::new();
    for (i, q) in reqs.into_iter().enumerate() {
        let r = b.run(q).await.map_err(|e| format!("step {i}: {e:?}"))?;
        if let AgentReply::Snapshot { text, .. } = &r {
            last_snapshot = text.clone();
        }
        println!("step {i}: {r:?}");
    }
    println!("final: {last_snapshot}");
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: agent-script <task.json> <start-url>");
        std::process::exit(2);
    }
    let src = std::fs::read_to_string(&args[0]).expect("read task");
    let src = src.replace("{START}", &args[1]);
    let reqs: Vec<AgentReq> = serde_json::from_str(&src).expect("task json");
    let exe = std::env::current_exe()
        .expect("exe")
        .with_file_name("manuk-renderer");
    let mut b = AgentBackend::from_env(exe, Box::new(NetFetcher), 800, 600);
    println!(
        "backend: {}",
        if b.is_isolated() {
            "isolated"
        } else {
            "in-process"
        }
    );
    let res = if b.is_isolated() {
        poll_now(run(&mut b, reqs))
    } else {
        tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(run(&mut b, reqs))
    };
    if let Err(e) = res {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
