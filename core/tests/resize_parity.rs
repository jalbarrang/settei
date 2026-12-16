#![allow(clippy::unwrap_used, reason = "test helpers stop on a broken fixture")]

use std::path::PathBuf;

use settei_core::resample::{Filter, resize_f32, resize_rgba8};

fn parity_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var("SETTEI_PARITY").unwrap_or("/tmp/settei-parity".into()));
    dir.join("cases.json").exists().then_some(dir)
}

fn read_f32(path: PathBuf) -> Vec<f32> {
    std::fs::read(path).unwrap().as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

struct Case {
    id: usize,
    size: (usize, usize),
    new_size: (usize, usize),
}

fn cases(dir: &std::path::Path) -> Vec<Case> {
    let text = std::fs::read_to_string(dir.join("cases.json")).unwrap();
    let numbers: Vec<usize> = text.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).map(|s| s.parse().unwrap()).collect();
    numbers.chunks(5).map(|c| Case { id: c[0], size: (c[1], c[2]), new_size: (c[3], c[4]) }).collect()
}

const FILTERS: [(&str, Filter); 3] = [("box", Filter::Box), ("bilinear", Filter::Bilinear), ("lanczos", Filter::Lanczos)];

#[test]
fn rgba_resize_matches_pillow_byte_for_byte() {
    let Some(dir) = parity_dir() else { return eprintln!("skipped: run tools/parity/resize_vectors.py first") };
    for Case { id, size, new_size } in cases(&dir) {
        let src = std::fs::read(dir.join(format!("rgba{id}.bin"))).unwrap();
        for (name, filter) in FILTERS {
            let want = std::fs::read(dir.join(format!("rgba{id}-{name}.bin"))).unwrap();
            let got = resize_rgba8(&src, size, new_size, filter);
            let off = got.iter().zip(&want).filter(|(a, b)| a != b).count();
            assert_eq!(off, 0, "case {id} {name}: {off} of {} bytes differ", want.len());
        }
    }
}

#[test]
fn float_resize_matches_pillow() {
    let Some(dir) = parity_dir() else { return eprintln!("skipped: run tools/parity/resize_vectors.py first") };
    for Case { id, size, new_size } in cases(&dir) {
        let src = read_f32(dir.join(format!("f{id}.bin")));
        for (name, filter) in FILTERS {
            let want = read_f32(dir.join(format!("f{id}-{name}.bin")));
            let got = resize_f32(&src, size, new_size, filter);
            let worst = got.iter().zip(&want).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
            assert!(worst < 1e-5, "case {id} {name}: worst difference {worst}");
        }
    }
}
