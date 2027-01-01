//! FL.S1.c: GUI tab isolation is on with `MANUK_ISOLATE` unset (Linux with Landlock), `=0` opts out, and agent
//! contexts stay opt-in. One test in its own binary: it edits the process environment.

use manuk_isolation::{agent_isolate_requested, isolate_requested, sandbox};

#[test]
fn isolation_defaults_on_for_tabs_and_zero_opts_out() {
    std::env::remove_var("MANUK_ISOLATE");
    // Where the sandbox is absent the default is off; on the Linux boxes that run this it must be there.
    if cfg!(target_os = "linux") {
        assert!(sandbox::supported(), "this Linux kernel has no Landlock");
    }
    assert_eq!(isolate_requested(), cfg!(target_os = "linux"));
    assert!(!agent_isolate_requested(), "agents stay opt-in");

    std::env::set_var("MANUK_ISOLATE", "0");
    assert!(!isolate_requested());
    assert!(!agent_isolate_requested());

    std::env::set_var("MANUK_ISOLATE", "1");
    let can = cfg!(any(target_os = "linux", target_os = "macos"));
    assert_eq!(isolate_requested(), can);
    assert_eq!(agent_isolate_requested(), can);
}
