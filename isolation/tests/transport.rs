//! FL.S1.f.a gate: the broker spawns `manuk-renderer` as a child and the two speak the protocol over the inherited
//! stream, on every OS (CI runs it on Windows). `--no-sandbox`: this is about the transport, not the confinement
//! (that is `escape.rs`). Red when the broker does not hand the stream over: the renderer exits instead of answering.

use manuk_isolation::proto::{Down, Up};
use manuk_isolation::{Renderer, RendererError};
use std::path::Path;
use std::time::Duration;

#[test]
fn a_page_loads_through_a_child_renderer_process() {
    let exe = Path::new(env!("CARGO_BIN_EXE_manuk-renderer"));
    let mut r = Renderer::spawn_with(exe, "a.example", &["--no-sandbox"]).expect("spawn");
    assert_ne!(r.pid(), std::process::id());
    // A stream that never answers or never closes fails the test instead of hanging it.
    r.set_deadline(Some(Duration::from_secs(60)));

    let mut asked = Vec::new();
    let mut fetch = |url: &str| {
        asked.push(url.to_string());
        // Bigger than a pipe or socket buffer, so the frame crosses in many reads.
        let filler = "x".repeat(1 << 20);
        let page = format!("<title>through the child</title><body><p>{filler}</p></body>");
        Ok((200, page.into_bytes()))
    };
    let url = "https://a.example/".to_string();
    match r.call(&Down::Navigate { url: url.clone() }, &mut fetch) {
        Ok(Up::Loaded {
            title, sandboxed, ..
        }) => {
            assert_eq!(title, "through the child");
            assert!(!sandboxed);
        }
        other => panic!("expected Loaded, got {other:?}"),
    }

    // A second round trip, then the child's death is seen as end of stream (not as silence until the deadline).
    assert_eq!(r.call(&Down::Ping, &mut fetch), Ok(Up::Pong));
    match r.call(&Down::Abort, &mut fetch) {
        Err(RendererError::Dead { .. }) => {}
        other => panic!("expected Dead, got {other:?}"),
    }
    assert_eq!(asked, [url], "the renderer's fetch came to the broker");
}
