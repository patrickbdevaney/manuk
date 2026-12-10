//! W7.H8.f: decode one elementary stream with one candidate decoder, compare every frame to an
//! ffmpeg reference (raw I420), print one TSV row. Usage: h8f-bench <cand> <es> <ref.yuv>
use std::io::Read;
use std::time::Instant;

fn ivf_packets(d: &[u8]) -> Vec<&[u8]> {
    let hl = u16::from_le_bytes([d[6], d[7]]) as usize;
    let mut p = hl;
    let mut v = vec![];
    while p + 12 <= d.len() {
        let n = u32::from_le_bytes([d[p], d[p + 1], d[p + 2], d[p + 3]]) as usize;
        p += 12;
        if p + n > d.len() { break; }
        v.push(&d[p..p + n]);
        p += n;
    }
    v
}

fn crop(p: &[u8], stride: usize, w: usize, h: usize, out: &mut Vec<u8>) {
    for r in 0..h { out.extend_from_slice(&p[r * stride..r * stride + w]); }
}

/// Decode all; each produced frame is appended as tight I420 into one Vec per frame.
fn run(cand: &str, es: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let mut out: Vec<Vec<u8>> = vec![];
    match cand {
        "rusty_h264-decoder" => {
            let mut d = rusty_h264_decoder::Decoder::new();
            let fr = d.decode_stream(es).map_err(|e| format!("{e:?}"))?;
            for f in fr { let mut b = f.y; b.extend(f.u); b.extend(f.v); out.push(b); }
        }
        "rust_h264" => {
            use rust_h264::decoder::OrderedDecoder;
            let nals = rust_h264::nal::parse_annex_b(es);
            let mut d = OrderedDecoder::new();
            for n in &nals {
                for f in d.decode_nal(n).map_err(|e| format!("{e:?}"))? { let mut b = f.y; b.extend(f.u); b.extend(f.v); out.push(b); }
            }
            for f in d.flush() { let mut b = f.y; b.extend(f.u); b.extend(f.v); out.push(b); }
        }
        "sillstone-h264" => {
            let lim = sillstone_h264::Limits { max_frames: 1 << 20, ..Default::default() };
            let fr = sillstone_h264::decode_with_limits(es, &lim).map_err(|e| format!("{e:?}"))?;
            for f in fr { let mut b = f.y; b.extend(f.cb); b.extend(f.cr); out.push(b); }
        }
        "vp8-decoder" => {
            let mut d = vp8_decoder::Decoder::new();
            for p in ivf_packets(es) {
                if let Some(pic) = d.decode(p).map_err(|e| format!("{e:?}"))? { out.push(pic.to_i420()); }
            }
        }
        "fabric_vp8" => {
            let mut d = fabric_vp8::Decoder::new();
            for p in ivf_packets(es) {
                if let Some(pic) = d.decode(p).map_err(|e| format!("{e:?}"))? {
                    let (w, h) = (pic.width, pic.height);
                    let (cw, ch) = ((w + 1) / 2, (h + 1) / 2);
                    let mut b = vec![];
                    crop(&pic.y, pic.y_stride, w, h, &mut b);
                    crop(&pic.u, pic.uv_stride, cw, ch, &mut b);
                    crop(&pic.v, pic.uv_stride, cw, ch, &mut b);
                    out.push(b);
                }
            }
        }
        "rusty_vp9" => {
            let mut d = rusty_vp9::Vp9Decoder::new();
            let pk = ivf_packets(es);
            let mut drain = |d: &mut rusty_vp9::Vp9Decoder, out: &mut Vec<Vec<u8>>| -> Result<(), String> {
                loop {
                    match d.next_frame() {
                        Ok(f) => {
                            let (w, h) = (f.width as usize, f.height as usize);
                            let (cw, ch) = ((w + 1) / 2, (h + 1) / 2);
                            let mut b = vec![];
                            crop(&f.planes[0], f.strides[0], w, h, &mut b);
                            crop(&f.planes[1], f.strides[1], cw, ch, &mut b);
                            crop(&f.planes[2], f.strides[2], cw, ch, &mut b);
                            out.push(b);
                        }
                        Err(rusty_vp9::Error::Again) | Err(rusty_vp9::Error::Eof) => return Ok(()),
                        Err(e) => return Err(format!("{e:?}")),
                    }
                }
            };
            for p in pk { d.push(p, None).map_err(|e| format!("{e:?}"))?; drain(&mut d, &mut out)?; }
            d.flush(); drain(&mut d, &mut out)?;
        }
        "vp9dec" => {
            let mut d = vp9dec::Decoder::new();
            for p in ivf_packets(es) {
                for df in d.decode_frame(p).map_err(|e| format!("{e:?}"))? {
                    if let Some(f) = df.frame {
                        let mut b = f.y.as_u8().to_vec(); b.extend(f.u.as_u8()); b.extend(f.v.as_u8()); out.push(b);
                    }
                }
            }
        }
        "fabric_vp9" => {
            let mut d = fabric_vp9::Decoder::new();
            for p in ivf_packets(es) {
                for pic in d.decode(p).map_err(|e| format!("{e:?}"))? {
                    let mut b = vec![];
                    for pl in &pic.planes {
                        match &pl.samples {
                            fabric_vp9::Samples::Eight(v) => crop(v, pl.stride, pl.width, pl.height, &mut b),
                            _ => return Err("high bit depth".into()),
                        }
                    }
                    out.push(b);
                }
            }
        }
        _ => return Err("unknown candidate".into()),
    }
    Ok(out)
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (cand, esp, refp) = (a[1].clone(), &a[2], &a[3]);
    let es = std::fs::read(esp).unwrap();
    let mut reff = std::fs::File::open(refp).unwrap();
    let fsz: usize = a[4].parse().unwrap(); // bytes per reference frame
    let t = Instant::now();
    let c2 = cand.clone();
    let r = std::thread::Builder::new().stack_size(256 << 20).spawn(move || {
        std::panic::catch_unwind(|| run(&c2, &es)).map_err(|_| "PANIC".to_string()).and_then(|x| x)
    }).unwrap().join().unwrap();
    let ms = t.elapsed().as_secs_f64() * 1e3;
    match r {
        Err(e) => println!("{cand}\t{esp}\t0\t0\t{ms:.0}\t-\tERR {}", e.chars().take(80).collect::<String>().replace('\t', " ")),
        Ok(fr) => {
            let mut exact = 0usize;
            let mut buf = vec![0u8; fsz];
            for f in &fr {
                if reff.read_exact(&mut buf).is_err() { break; }
                if f.len() == fsz && *f == buf { exact += 1; }
            }
            println!("{cand}\t{esp}\t{}\t{exact}\t{ms:.0}\t{:.2}\tOK", fr.len(), ms / fr.len().max(1) as f64);
        }
    }
}
