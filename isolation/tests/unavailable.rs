//! FL.S1.d: where there is no sandbox (Windows), isolation reports "unavailable" and everything runs in-process. CI runs this on Windows. One
//! test in its own binary: it edits the process environment.

use manuk_isolation::{
    agent_isolate_requested, isolate_requested, requested_given, unavailable_reason,
};

#[test]
fn isolation_is_unavailable_without_a_sandbox() {
    // The decision, for an unavailable platform, on any host: never isolate, whatever was asked.
    for env in [None, Some("0"), Some("1")] {
        for by_default in [false, true] {
            assert!(!requested_given(env, Some("no sandbox here"), by_default));
        }
    }
    assert!(requested_given(Some("1"), None, false));
    assert!(requested_given(None, None, true));
    assert!(!requested_given(Some("0"), None, true));

    // This host.
    let can = cfg!(any(target_os = "linux", target_os = "macos"));
    assert_eq!(unavailable_reason().is_none(), can);
    std::env::set_var("MANUK_ISOLATE", "1");
    assert_eq!(isolate_requested(), can);
    assert_eq!(agent_isolate_requested(), can);
    #[cfg(not(unix))]
    {
        let e = manuk_isolation::Renderer::spawn(std::path::Path::new("x"), "a.example")
            .err()
            .expect("no renderer can be spawned here");
        assert_eq!(e.kind(), std::io::ErrorKind::Unsupported);
    }
}
