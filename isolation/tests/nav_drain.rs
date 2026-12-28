//! FL.H2.d gate: what a page's scripts ask for while handling an event (`form.submit()`, `requestSubmit()` after a
//! fetch, `history.pushState`, `location` at load) leaves the renderer with that event's reply. Red control: run with
//! `MANUK_NO_EVENT_NAV_DRAIN=1` (the renderer inherits it).
use manuk_isolation::proto::{Down, TabReply, TabReq, Up};
use manuk_isolation::{NetFetcher, Renderer};
use std::io::{Read, Write};
use std::path::PathBuf;

const KEYDOWN: &str = "<form id=f action=/found><textarea name=q style='display:block;width:200px;height:60px'></textarea></form>\
<script>document.querySelector('textarea').addEventListener('keydown',function(e){\
if(e.key==='Enter'){e.preventDefault();document.getElementById('f').submit()}})</script>";

const FETCH: &str = "<form id=f action=/found><input name=q style='display:block;width:200px;height:60px'></form>\
<script>document.querySelector('input').addEventListener('keydown',function(e){\
if(e.key!=='Enter')return;e.preventDefault();\
fetch('/data').then(function(r){return r.text()}).then(function(){document.getElementById('f').requestSubmit()})})</script>";

const SPA: &str = "<a href=/x style='display:block;height:60px'>go</a>\
<script>document.querySelector('a').addEventListener('click',function(e){\
e.preventDefault();history.pushState({},'','/routed')})</script>";

const REDIRECT: &str = "<script>location.href='/found'</script>";

fn serve() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for sock in l.incoming() {
            let Ok(mut sock) = sock else { continue };
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                let body = match req.split_whitespace().nth(1).unwrap_or("/") {
                    "/keydown" => KEYDOWN,
                    "/fetch" => FETCH,
                    "/spa" => SPA,
                    "/redirect" => REDIRECT,
                    _ => "ok",
                };
                let _ = write!(
                    sock,
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncache-control: no-store\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    port
}

fn tab(r: &mut Renderer, q: TabReq) -> TabReply {
    match r.call(&Down::Tab(q), &mut NetFetcher).unwrap() {
        Up::Tab(t) => t,
        o => panic!("{o:?}"),
    }
}

fn open(port: u16, path: &str) -> Renderer {
    let url = format!("http://127.0.0.1:{port}{path}");
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_manuk-renderer"));
    let site = manuk_isolation::site_of(&url).unwrap();
    let mut r = Renderer::spawn_with(&exe, &site, &[]).unwrap();
    let opened = tab(
        &mut r,
        TabReq::Load {
            url,
            w: 320,
            h: 240,
            post: None,
        },
    );
    assert!(matches!(opened, TabReply::Loaded { .. }), "{opened:?}");
    r
}

fn click(r: &mut Renderer) -> TabReply {
    tab(r, TabReq::Click { x: 20.0, y: 30.0 })
}

fn enter(r: &mut Renderer) -> TabReply {
    tab(
        r,
        TabReq::Key {
            key: "Enter".into(),
            down: true,
            shift: false,
            meta: false,
        },
    )
}

#[test]
fn a_form_submit_from_a_cancelled_keydown_leaves_with_the_key() {
    let mut r = open(serve(), "/keydown");
    click(&mut r);
    let reply = enter(&mut r);
    let TabReply::Clicked { navigate, .. } = &reply else {
        panic!("{reply:?}")
    };
    assert!(
        navigate.as_deref().is_some_and(|u| u.contains("/found?q=")),
        "{reply:?}"
    );
}

#[test]
fn a_request_submit_after_a_fetch_leaves_with_a_pump() {
    let mut r = open(serve(), "/fetch");
    click(&mut r);
    let mut got = match enter(&mut r) {
        TabReply::Clicked { navigate, .. } => navigate,
        o => panic!("{o:?}"),
    };
    for _ in 0..20 {
        if got.is_some() {
            break;
        }
        match tab(&mut r, TabReq::Pump) {
            TabReply::Pumped {
                navigate, redirect, ..
            } => {
                assert!(!redirect || navigate.is_none(), "an input came first");
                got = navigate;
            }
            o => panic!("{o:?}"),
        }
    }
    assert!(
        got.as_deref().is_some_and(|u| u.contains("/found?q=")),
        "{got:?}"
    );
}

#[test]
fn push_state_from_a_click_reaches_the_broker() {
    let mut r = open(serve(), "/spa");
    let reply = click(&mut r);
    let TabReply::Clicked {
        navigate, history, ..
    } = &reply
    else {
        panic!("{reply:?}")
    };
    assert!(navigate.is_none(), "{reply:?}");
    assert!(
        history
            .iter()
            .any(|(k, u)| *k == 0 && u.ends_with("/routed")),
        "{reply:?}"
    );
}

#[test]
fn a_load_time_location_is_reported_as_a_redirect() {
    let mut r = open(serve(), "/redirect");
    let reply = tab(&mut r, TabReq::Pump);
    let TabReply::Pumped {
        navigate, redirect, ..
    } = &reply
    else {
        panic!("{reply:?}")
    };
    assert!(
        navigate.as_deref().is_some_and(|u| u.ends_with("/found")) && *redirect,
        "{reply:?}"
    );
}
