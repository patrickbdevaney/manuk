//! FL.S1.f.a.a gate: a renderer that stops reading, or stops mid-frame, is declared `Hung` within the deadline, and
//! one that is only slow is not. CI runs it on Windows, where the pipes have no timeouts of their own.
//!
//! No test harness: this binary is also the misbehaving child (`--stall=<how>`), speaking over the real transport.
//! Red when `transport::set_timeouts` does not bound the ends: the stalled cases never return.

use manuk_isolation::proto::{self, Down, Up};
use manuk_isolation::{transport, Renderer, RendererError};
use std::io::{Read, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const DEADLINE: Duration = Duration::from_secs(2);
/// Longer than this and the call is not bounded at all.
const GIVE_UP: Duration = Duration::from_secs(30);
/// Far more than a pipe or socket buffer.
const BIG: usize = 4 << 20;

fn main() {
    if let Some(how) = std::env::args().find_map(|a| a.strip_prefix("--stall=").map(str::to_string))
    {
        return child(&how);
    }
    let big = Down::Navigate {
        url: "x".repeat(BIG),
    };
    let hung = || {
        Err(RendererError::Hung {
            after_ms: DEADLINE.as_millis() as u64,
        })
    };

    check("mid-frame", Down::Ping, hung());
    check("no-read", big.clone(), hung());
    // Slower than the deadline in total, never silent for it.
    check("slow-writer", Down::Ping, Ok(Up::Pong));
    check("slow-reader", big, Ok(Up::Pong));
}

fn check(how: &'static str, send: Down, want: Result<Up, RendererError>) {
    let exe = std::env::current_exe().expect("own path");
    let stall = format!("--stall={how}");
    let mut r = Renderer::spawn_with(&exe, "a.example", &["--no-sandbox", &stall]).expect("spawn");
    r.set_deadline(Some(DEADLINE));

    let (done, result) = mpsc::channel();
    std::thread::spawn(move || {
        let started = Instant::now();
        let mut fetch = |_: &str| Err("no fetches here".to_string());
        let got = r.call(&send, &mut fetch);
        let _ = done.send((got, started.elapsed()));
    });
    let (got, took) = result
        .recv_timeout(GIVE_UP)
        .unwrap_or_else(|e| panic!("{how}: the broker was still blocked after {GIVE_UP:?} ({e})"));
    assert_eq!(got, want, "{how}, after {took:?}");
    // Both outcomes need the deadline to have passed, or the case did not exercise it.
    assert!(took >= DEADLINE, "{how}: took only {took:?}");
    assert!(took < DEADLINE * 5, "{how}: took {took:?}");
    println!("test {how} ... ok ({took:?})");
}

fn child(how: &str) {
    let (mut r, mut w) = transport::inherited().expect("transport");
    let mut pong = Vec::new();
    proto::write(&mut pong, &Up::Pong).expect("encode");
    match how {
        "no-read" => {}
        "mid-frame" => {
            // A length and the first byte of the body, then nothing.
            w.write_all(&pong[..5]).expect("partial frame");
            w.flush().expect("flush");
        }
        "slow-writer" => {
            let _: Option<Down> = proto::read(&mut r).expect("request");
            for piece in pong.chunks(pong.len().div_ceil(5)) {
                std::thread::sleep(Duration::from_millis(600));
                w.write_all(piece).expect("piece");
                w.flush().expect("flush");
            }
        }
        "slow-reader" => {
            let mut len = [0u8; 4];
            r.read_exact(&mut len).expect("length");
            let mut body = vec![0u8; u32::from_be_bytes(len) as usize];
            for piece in body.chunks_mut(BIG / 6) {
                std::thread::sleep(Duration::from_millis(500));
                r.read_exact(piece).expect("body");
            }
            w.write_all(&pong).expect("pong");
            w.flush().expect("flush");
        }
        other => panic!("unknown stall {other}"),
    }
    // The broker kills a child it calls hung; this only stops one outliving a failed run.
    std::thread::sleep(GIVE_UP * 2);
}
