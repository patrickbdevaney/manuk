//! W7.S5.t: hostile containers must come back as a `Result`, quickly and without a memory bomb.
//! Every file here once panicked, hung or asked for gigabytes inside `re_mp4` / `matroska-demuxer`;
//! `docs/sprint/w7/SECURITY-SCORECARD.md` names the site behind each. A regression shows up as a
//! timeout (hang), a process abort (allocation) or a failed thread (panic).

use std::sync::mpsc;
use std::time::Duration;

/// `demux` on a worker thread, so a hang is a failure instead of a stuck test run.
fn demux_within(name: &str, bytes: Vec<u8>) -> Result<manuk_media::Movie, manuk_media::DemuxError> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || tx.send(manuk_media::demux(&bytes)));
    rx.recv_timeout(Duration::from_secs(10))
        .unwrap_or_else(|e| panic!("{name}: demux hung or panicked ({e})"))
}

#[test]
fn every_fuzz_repro_is_survived() {
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/sprint/w7/fuzz-repros/media_demux"
    );
    let mut seen = 0;
    for entry in std::fs::read_dir(dir).expect("repro directory") {
        let path = entry.expect("repro entry").path();
        let _ = demux_within(
            &path.display().to_string(),
            std::fs::read(&path).expect("repro"),
        );
        seen += 1;
    }
    assert_eq!(seen, 9, "a repro was added or lost: update this count");
}

/// A `trun` with no per-sample fields costs the file nothing per sample, so its count alone decided
/// how large a table was built. Not found by the fuzzer: it needs a four-byte value it rarely hits.
#[test]
fn a_four_billion_sample_run_is_refused() {
    let mut bytes = include_bytes!("../../../fuzz/seeds/media_demux/frag.mp4").to_vec();
    let trun = bytes
        .windows(4)
        .position(|w| w == b"trun")
        .expect("fixture has a trun");
    bytes[trun + 4..trun + 8].copy_from_slice(&[0; 4]); // version 0, no optional fields
    bytes[trun + 8..trun + 12].copy_from_slice(&u32::MAX.to_be_bytes());
    let err = demux_within("trun bomb", bytes).expect_err("must be refused");
    assert!(err.to_string().contains("too many samples"), "{err}");
}
