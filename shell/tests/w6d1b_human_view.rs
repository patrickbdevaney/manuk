//! W7.H0 (supersedes W6.D1.b): the window's DEFAULT human view is the manuk ENGINE. `manuk view-frame` is the shell's frame path
//! run headless: with the default config the frame must come from the engine (no CDP target) and show
//! the fixture's pixels; `--chrome-view` / MANUK_HUMAN_VIEW=chrome must NOT (that is the red case).

use std::io::Write;
use std::process::Command;

const FIXTURE: &str =
    "<html><body style='margin:0'><div style='background:#12ab34;height:200px;overflow:hidden'>\
<h1>manuk-human-view-fixture-7731</h1></div></body></html>";

fn run(extra: &[&str], envs: &[(&str, &str)]) -> String {
    let dir = std::env::temp_dir().join(format!("w6d1b-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("fixture.html");
    std::fs::File::create(&f)
        .unwrap()
        .write_all(FIXTURE.as_bytes())
        .unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_manuk"));
    c.arg("view-frame")
        .arg(format!("file://{}", f.display()))
        .args(extra);
    for (k, v) in envs {
        c.env(k, v);
    }
    c.env_remove("MANUK_HUMAN_VIEW");
    for (k, v) in envs {
        c.env(k, v);
    }
    let o = c.output().expect("spawn manuk");
    assert!(
        o.status.success(),
        "view-frame failed: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).to_string()
}

fn assert_engine_frame(out: &str) {
    assert!(
        out.lines().any(|l| l == "source=engine"),
        "default frame did not come from the engine:\n{out}"
    );
    assert!(!out.contains("target="), "{out}");
    assert!(
        out.contains("size=") && out.contains("pixel0=[18, 171, 52, 255]"),
        "engine frame lacks the fixture's green:\n{out}"
    );
}

#[test]
fn default_config_shows_the_engine() {
    assert_engine_frame(&run(&[], &[]));
}

#[test]
fn explicit_engine_view_shows_the_engine() {
    assert_engine_frame(&run(&["--engine-view"], &[]));
}

#[test]
fn chrome_view_is_opt_in_and_turns_the_engine_assertion_red() {
    let out = run(&["--chrome-view"], &[]);
    assert!(out.contains("source=chrome target="), "{out}");
    let r = std::panic::catch_unwind(|| assert_engine_frame(&out));
    assert!(
        r.is_err(),
        "the engine assertion must go red on a Chrome frame:\n{out}"
    );
}

#[test]
fn env_chrome_is_opt_in_too() {
    let out = run(&[], &[("MANUK_HUMAN_VIEW", "chrome")]);
    assert!(out.contains("source=chrome target="), "{out}");
}
