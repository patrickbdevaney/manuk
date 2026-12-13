//! W7.S5.t: demux work stays linear on large hostile files. A per-frame or per-track linear search
//! is invisible to the fuzzer (inputs of at most 4 KiB) and takes minutes on the files built here.
//! These are timing gates, so they are ignored in debug: `cargo test --release -p manuk-media`.

use std::sync::mpsc;
use std::time::{Duration, Instant};

const BUDGET: Duration = Duration::from_secs(2);
const TRACKS: u32 = 50_000;
const FRAMES: u32 = 200_000;

fn demux_in_budget(name: &str, bytes: Vec<u8>) -> manuk_media::Movie {
    let (tx, rx) = mpsc::channel();
    let len = bytes.len();
    std::thread::spawn(move || {
        let start = Instant::now();
        let movie = manuk_media::demux(&bytes);
        tx.send((start.elapsed(), movie))
    });
    let (took, movie) = rx
        .recv_timeout(BUDGET)
        .unwrap_or_else(|e| panic!("{name} ({len} bytes): not done within {BUDGET:?} ({e})"));
    eprintln!("{name}: {len} bytes in {took:?}");
    movie.unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// An EBML element with an 8-byte size, which every reader must accept.
fn el(id: u32, body: &[u8]) -> Vec<u8> {
    let id = id.to_be_bytes();
    let mut out = id[id.iter().position(|&b| b != 0).unwrap()..].to_vec();
    out.extend_from_slice(&((1u64 << 56) | body.len() as u64).to_be_bytes());
    out.extend_from_slice(body);
    out
}

fn uint(id: u32, v: u32) -> Vec<u8> {
    el(id, &v.to_be_bytes())
}

fn webm(tracks: u32, clusters: &[u8]) -> Vec<u8> {
    let doc = [el(0x4282, b"webm"), uint(0x4287, 4), uint(0x4285, 2)].concat();
    let header = el(0x1A45DFA3, &doc);
    let info = [
        uint(0x2AD7B1, 1_000_000),
        el(0x4D80, b"gen"),
        el(0x5741, b"gen"),
    ];
    let info = el(0x1549A966, &info.concat());
    let entries: Vec<u8> = (1..=tracks)
        .flat_map(|n| {
            let body = [
                uint(0xD7, n),
                uint(0x73C5, n),
                uint(0x83, 2),
                el(0x86, b"A_OPUS"),
            ]
            .concat();
            el(0xAE, &body)
        })
        .collect();
    let segment = [&info[..], &el(0x1654AE6B, &entries), clusters].concat();
    [header, el(0x18538067, &segment)].concat()
}

/// Track number (a 3-byte vint), relative timestamp, keyframe flag, payload.
fn block(track: u32, at: i16, data: &[u8]) -> Vec<u8> {
    let mut b = (0x20_0000 | track).to_be_bytes()[1..].to_vec();
    b.extend_from_slice(&at.to_be_bytes());
    b.push(0x80);
    b.extend_from_slice(data);
    b
}

#[test]
#[cfg_attr(debug_assertions, ignore = "timing gate: run with --release")]
fn webm_with_very_many_tracks_and_frames_is_linear() {
    const PER_CLUSTER: u32 = 10_000;
    // Every frame belongs to the LAST track, the worst case for a search from the front.
    let clusters: Vec<u8> = (0..FRAMES / PER_CLUSTER)
        .flat_map(|c| {
            let mut body = uint(0xE7, c * PER_CLUSTER);
            for i in 0..PER_CLUSTER {
                body.extend(el(0xA3, &block(TRACKS, i as i16, &[1])));
            }
            el(0x1F43B675, &body)
        })
        .collect();
    let movie = demux_in_budget("webm tracks x frames", webm(TRACKS, &clusters));
    assert_eq!(movie.tracks.len(), TRACKS as usize);
    let last = movie.tracks.last().unwrap();
    assert_eq!(last.samples.len(), FRAMES as usize);
    assert_eq!(last.samples[0].duration, 1_000_000);
    assert_eq!(last.samples[FRAMES as usize - 1].duration, 1_000_000);
}

/// A `BlockGroup` leaves the reader past the frame, so its offset is found by searching. A large
/// `Void` of near-matches in front of a large frame makes a naive search cost (size)².
#[test]
#[cfg_attr(debug_assertions, ignore = "timing gate: run with --release")]
fn webm_frame_search_is_linear() {
    const N: usize = 2 << 20;
    let mut payload = vec![0u8; N];
    payload[N - 1] = 1;
    let group = [el(0xA1, &block(1, 0, &payload)), uint(0x9B, 20)].concat();
    let cluster = [uint(0xE7, 0), el(0xEC, &vec![0; N]), el(0xA0, &group)].concat();
    let bytes = webm(1, &el(0x1F43B675, &cluster));
    let want = bytes.len() - el(0x9B, &[0; 4]).len() - N;
    let movie = demux_in_budget("webm frame search", bytes);
    assert_eq!(movie.tracks[0].samples[0].offset, want as u64);
}

fn mp4_box(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = (body.len() as u32 + 8).to_be_bytes().to_vec();
    out.extend_from_slice(name);
    out.extend_from_slice(body);
    out
}

/// The first box called `name` among the siblings in `boxes`, header included.
fn child<'a>(mut boxes: &'a [u8], name: &[u8; 4]) -> &'a [u8] {
    loop {
        let size = u32::from_be_bytes(boxes[..4].try_into().unwrap()) as usize;
        if &boxes[4..8] == name {
            return &boxes[..size];
        }
        boxes = &boxes[size..];
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "timing gate: run with --release")]
fn mp4_with_very_many_tracks_is_linear() {
    let seed: &[u8] = include_bytes!("../../../fuzz/seeds/media_demux/frag.mp4");
    let moov = &child(seed, b"moov")[8..];
    let trak = child(moov, b"trak");
    let trex = child(&child(moov, b"mvex")[8..], b"trex");
    // `track_id` sits 20 bytes into a version-0 `tkhd` and 12 into a `trex`.
    let tkhd_id = 8 + 20;
    assert_eq!(&trak[12..16], b"tkhd");

    let mut traks = child(moov, b"mvhd").to_vec();
    let mut trexs = Vec::new();
    for id in 1..=TRACKS {
        let at = traks.len();
        traks.extend_from_slice(trak);
        traks[at + tkhd_id..at + tkhd_id + 4].copy_from_slice(&id.to_be_bytes());
        let at = trexs.len();
        trexs.extend_from_slice(trex);
        trexs[at + 12..at + 16].copy_from_slice(&id.to_be_bytes());
    }
    traks.extend(mp4_box(b"mvex", &trexs));

    // One fragment per track, all naming the last one: each costs a `trak` and a `trex` lookup.
    let tfhd = mp4_box(b"tfhd", &[[0; 4], TRACKS.to_be_bytes()].concat());
    let trafs = mp4_box(b"traf", &tfhd).repeat(TRACKS as usize);
    let moof = [mp4_box(b"mfhd", &[0; 8]), trafs].concat();

    let bytes = [
        child(seed, b"ftyp"),
        &mp4_box(b"moov", &traks),
        &mp4_box(b"moof", &moof),
    ]
    .concat();
    let movie = demux_in_budget("mp4 tracks", bytes);
    assert_eq!(movie.tracks.len(), TRACKS as usize);
    assert!(movie
        .tracks
        .iter()
        .all(|t| t.codec.as_deref().is_some_and(|c| c.starts_with("avc1"))));
}
