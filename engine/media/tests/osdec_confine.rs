//! W7.H8.e gate: the OS-decoder child is confined. Hostile bytes that make ffmpeg reach for the network
//! (an HLS playlist whose segment is an http URL) or for files outside its tmp dir get nothing, and each
//! confinement layer is load-bearing on its own. The unconfined control run MUST reach the listener /
//! read the file, or the test is vacuous and fails.
//!
//! The hostile runs call `osdec::run_confined` with a deliberately permissive ffmpeg argv (HLS demuxer,
//! http in the protocol whitelist): production argv already refuses both, so this isolates what the
//! *confinement* allows when ffmpeg itself is fully cooperative with the attacker.
#![cfg(target_os = "linux")]

use manuk_media::osdec::{self, Confine};
use std::io::Read;
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;

fn ffmpeg() -> &'static Path {
    osdec::ffmpeg().expect("system ffmpeg required for the W7.H8.e gate")
}

/// Run a hostile HLS playlist pointing at a local listener; return how many TCP connections arrived.
fn hls_connections(c: Confine) -> usize {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let m3u8 = format!(
        "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:1.0,\nhttp://127.0.0.1:{port}/seg0.ts\n#EXT-X-ENDLIST\n"
    );
    let args = [
        "-v",
        "error",
        "-nostdin",
        "-rw_timeout",
        "2000000",
        "-protocol_whitelist",
        "file,http,tcp,hls",
        "-f",
        "hls",
        "-i",
        "@IN",
        "-f",
        "null",
        "-",
    ];
    // Answer each connection with a 404 from a thread so ffmpeg does not hang on the control run.
    l.set_nonblocking(true).unwrap();
    let out = osdec::run_confined(ffmpeg(), &args, m3u8.as_bytes(), 1 << 20, c).unwrap();
    assert!(!out.timed_out, "{c:?}: child hit the wall clock");
    let mut n = 0;
    while let Ok((s, _)) = l.accept() {
        let _ = s.set_nonblocking(false);
        n += 1;
    }
    n
}

#[test]
fn hostile_hls_cannot_open_a_socket() {
    let control = hls_connections(Confine::NONE);
    assert!(
        control >= 1,
        "control: unconfined ffmpeg never connected ({control}); the probe is vacuous"
    );
    for c in [
        Confine::ALL,
        Confine {
            seccomp: true,
            landlock: false,
        },
        Confine {
            seccomp: false,
            landlock: true,
        },
    ] {
        assert_eq!(
            hls_connections(c),
            0,
            "{c:?}: confined child reached the network"
        );
    }
}

/// Copy a file the child should not be able to read to stdout; return the bytes that came out.
fn exfil(c: Confine, path: &Path) -> Vec<u8> {
    let p = path.to_str().unwrap();
    let args = [
        "-v", "error", "-nostdin", "-f", "data", "-i", p, "-map", "0", "-c", "copy", "-f", "data",
        "pipe:1",
    ];
    osdec::run_confined(ffmpeg(), &args, b"", 1 << 20, c)
        .unwrap()
        .stdout
}

#[test]
fn hostile_argv_cannot_read_outside_its_tmp_dir() {
    let secret = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    assert!(
        !exfil(Confine::NONE, &secret).is_empty(),
        "control: unconfined read produced nothing"
    );
    assert!(
        exfil(Confine::ALL, &secret).is_empty(),
        "confined child read a file outside its grants"
    );
}

#[test]
fn hostile_argv_cannot_write_files() {
    let target = std::env::temp_dir().join(format!("manuk-osdec-write-{}.raw", std::process::id()));
    let _ = std::fs::remove_file(&target);
    let t = target.to_str().unwrap();
    let args = [
        "-v",
        "error",
        "-nostdin",
        "-f",
        "lavfi",
        "-i",
        "testsrc=size=32x32:duration=0.2",
        "-f",
        "rawvideo",
        "-y",
        t,
    ];
    osdec::run_confined(ffmpeg(), &args, b"", 1 << 20, Confine::ALL).unwrap();
    assert!(!target.exists(), "confined child created {t}");
    osdec::run_confined(ffmpeg(), &args, b"", 1 << 20, Confine::NONE).unwrap();
    assert!(
        target.exists(),
        "control: unconfined child did not write; the probe is vacuous"
    );
    let _ = std::fs::remove_file(&target);
}

#[test]
fn output_cap_stops_an_endless_stream() {
    let args = [
        "-v",
        "error",
        "-nostdin",
        "-f",
        "lavfi",
        "-i",
        "testsrc=size=320x240",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "pipe:1",
    ];
    let t = std::time::Instant::now();
    let out = osdec::run_confined(ffmpeg(), &args, b"", 4 << 20, Confine::ALL).unwrap();
    assert!(
        out.truncated && out.stdout.len() == 4 << 20,
        "len {}",
        out.stdout.len()
    );
    assert!(t.elapsed().as_secs() < 20, "cap took {:?}", t.elapsed());
}

fn gen(args: &[&str], name: &str) -> Vec<u8> {
    let p = std::env::temp_dir().join(format!("manuk-osdec-fx-{}-{name}", std::process::id()));
    let st = Command::new(ffmpeg())
        .args(["-y", "-v", "error"])
        .args(args)
        .arg(&p)
        .status()
        .unwrap();
    assert!(st.success(), "fixture {name}");
    let mut b = Vec::new();
    std::fs::File::open(&p)
        .unwrap()
        .read_to_end(&mut b)
        .unwrap();
    let _ = std::fs::remove_file(&p);
    b
}

#[test]
fn high_profile_h264_and_vp9_decode_through_the_confined_child() {
    let lavfi = [
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=320x240:rate=30:duration=1",
    ];
    let h264 = gen(
        &[
            &lavfi[..],
            &[
                "-c:v",
                "libx264",
                "-profile:v",
                "high",
                "-bf",
                "3",
                "-pix_fmt",
                "yuv420p",
            ],
        ]
        .concat(),
        "high.mp4",
    );
    let vp9 = gen(&[&lavfi[..], &["-c:v", "libvpx-vp9"]].concat(), "vp9.webm");
    for (name, b) in [("h264-high", h264), ("vp9", vp9)] {
        let movie = manuk_media::demux(&b).unwrap_or_else(|e| panic!("{name} demux {e:?}"));
        let vt = movie
            .tracks
            .iter()
            .find(|t| t.kind == manuk_media::TrackKind::Video)
            .unwrap();
        let tl =
            manuk_media::FrameTimeline::decode(vt, &b).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(tl.len(), 30, "{name} frames");
        assert!(!tl.frames()[15].is_uniform(), "{name}: blank picture");
    }
}
