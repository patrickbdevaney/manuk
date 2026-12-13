//! W7.S5.t.css_parse.20261211.a: CSS nested thousands of levels must not take `manuk` down.
//!
//! Each page nests one construct 20,000 levels deep and is rendered by the real binary, which must
//! exit 0 with a peak RSS under 500 MB. Before the bound in `engine/css/src/nesting.rs`, most of
//! them ended in "thread 'main' has overflowed its stack".
#![cfg(all(unix, feature = "stylo", feature = "spidermonkey"))]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const DEPTH: usize = 20_000;
const MAX_RSS_KB: i64 = 500 * 1024;

fn nest(open: &str, core: &str, close: &str) -> String {
    format!("{}{core}{}", open.repeat(DEPTH), close.repeat(DEPTH))
}

fn sheet(css: String) -> String {
    format!("<style>{css}</style><p id=t>hi</p>")
}

fn script(js: String) -> String {
    format!("<p id=t>hi</p><script>var e=document.getElementById('t');{js}</script>")
}

/// A JS expression for the same nesting, so the page itself stays small.
fn js(open: &str, core: &str, close: &str) -> String {
    format!("'{open}'.repeat({DEPTH})+'{core}'+'{close}'.repeat({DEPTH})")
}

fn shapes() -> Vec<(&'static str, String)> {
    let calc = || nest("calc(", "1px", ")");
    vec![
        ("media", sheet(nest("@media all{", "p{color:red}", "}"))),
        ("layer", sheet(nest("@layer a{", "p{color:red}", "}"))),
        ("style-rule", sheet(nest("p{", "color:red", "}"))),
        (
            "supports-paren",
            sheet(format!(
                "@supports {}{{p{{color:red}}}}",
                nest("(", "color:red", ")")
            )),
        ),
        (
            "media-paren",
            sheet(format!(
                "@media {}{{p{{color:red}}}}",
                nest("(", "min-width:1px", ")")
            )),
        ),
        ("calc", sheet(format!("p{{width:{}}}", calc()))),
        (
            "not",
            sheet(format!("{}{{color:red}}", nest(":not(", "p", ")"))),
        ),
        (
            "is",
            sheet(format!("{}{{color:red}}", nest(":is(", "p", ")"))),
        ),
        (
            "var",
            sheet(format!("p{{width:{}}}", nest("var(--a,", "1px", ")"))),
        ),
        (
            "custom-property",
            sheet(format!("p{{--x:{};color:var(--x)}}", nest("[", "", "]"))),
        ),
        (
            "style-attribute",
            format!("<p style=\"width:{}\">hi</p>", calc()),
        ),
        (
            "color-mix",
            sheet(format!(
                "p{{color:{}}}",
                nest("color-mix(in srgb, ", "red", ", red)")
            )),
        ),
        (
            "supports-not-chain",
            sheet(format!(
                "@supports {}(color:red){{p{{color:red}}}}",
                "not ".repeat(DEPTH)
            )),
        ),
        // Our own parser counts braces without reading strings, so it finds these at-rules.
        (
            "at-rules-in-a-string",
            sheet(format!(
                "a{{content:\"{{}}\"}}{}\"}}",
                "@media all{".repeat(DEPTH)
            )),
        ),
        (
            "img-sizes",
            format!("<img src=a.png srcset=\"a.png 100w\" sizes=\"{}\">", calc()),
        ),
        (
            "js-query-selector",
            script(format!(
                "try{{document.querySelector({})}}catch(x){{}}",
                js(":not(", "p", ")")
            )),
        ),
        (
            "js-css-supports",
            script(format!(
                "CSS.supports({});CSS.supports('width',{})",
                js("(", "color:red", ")"),
                js("calc(", "1px", ")")
            )),
        ),
        (
            "js-el-style",
            script(format!(
                "e.style.width={c};e.style.margin={c};getComputedStyle(e).width",
                c = js("calc(", "1px", ")")
            )),
        ),
        (
            "js-insert-rule",
            script(format!(
                "var s=document.createElement('style');document.head.appendChild(s);\
                 try{{s.sheet.insertRule({})}}catch(x){{}}getComputedStyle(e).color",
                js("@media all{", "p{color:red}", "}")
            )),
        ),
    ]
}

/// Render `html`, returning the exit status (`Err` on a signal or a hang) and peak RSS in KiB.
fn render(dir: &Path, name: &str, html: &str) -> (Result<i32, String>, i64) {
    let page = dir.join(format!("{name}.html"));
    std::fs::write(&page, format!("<!doctype html>{html}")).expect("write page");
    #[allow(clippy::zombie_processes)] // reaped by wait4, which also reports the peak RSS
    let child = Command::new(env!("CARGO_BIN_EXE_manuk"))
        .arg("render")
        .arg(&page)
        .arg("-o")
        .arg(dir.join(format!("{name}.png")))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn manuk");
    let pid = child.id() as libc::pid_t;
    let started = Instant::now();
    loop {
        let mut status = 0;
        // SAFETY: `rusage` is plain data, and `pid` is our own unreaped child.
        let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
        let got = unsafe { libc::wait4(pid, &mut status, libc::WNOHANG, &mut usage) };
        assert!(got >= 0, "wait4 failed for {name}");
        if got == pid {
            let exit = if libc::WIFEXITED(status) {
                Ok(libc::WEXITSTATUS(status))
            } else {
                Err(format!("signal {}", libc::WTERMSIG(status)))
            };
            return (exit, usage.ru_maxrss);
        }
        if started.elapsed() > Duration::from_secs(120) {
            // SAFETY: as above.
            unsafe { libc::kill(pid, libc::SIGKILL) };
            unsafe { libc::waitpid(pid, &mut status, 0) };
            return (Err("still running after 120 s".into()), usage.ru_maxrss);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("manuk-nesting-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

#[test]
fn deeply_nested_css_is_survived() {
    let dir = scratch("deep");
    let mut failures = Vec::new();
    for (name, html) in shapes() {
        let (exit, rss) = render(&dir, name, &html);
        if exit != Ok(0) || rss >= MAX_RSS_KB {
            failures.push(format!("{name}: exit {exit:?}, peak RSS {rss} KiB"));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The bound must not reach ordinary CSS: five levels still style the innermost rule.
#[test]
fn five_nested_levels_still_style_the_innermost_rule() {
    let html = "<style>body{margin:0}\
        @media all{@supports (((((display:block))))){@layer a{@media (min-width:1px){@layer b{\
        #t:not(:is(:not(:is(:not(.x)))))\
        {width:calc(calc(calc(calc(calc(40px)))));height:40px;\
        background:var(--a,var(--b,var(--c,var(--d,var(--e,rgb(255,0,0))))))}\
        }}}}}</style><div id=t></div>";
    let dir = scratch("shallow");
    let (exit, _) = render(&dir, "five", html);
    assert_eq!(exit, Ok(0));
    let png = image::open(dir.join("five.png"))
        .expect("screenshot")
        .to_rgb8();
    assert_eq!(
        png.get_pixel(20, 20).0,
        [255, 0, 0],
        "innermost rule not applied"
    );
    assert_eq!(
        png.get_pixel(60, 20).0,
        [255, 255, 255],
        "calc() width not applied"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
