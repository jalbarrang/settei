#![allow(clippy::unwrap_used, reason = "test helpers stop on a broken fixture")]

use std::path::{Path, PathBuf};

use settei_core::cv_resize::resize_linear_u8;
use settei_core::sam::{PointLabel, Sam, find_models};

fn parity_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var("SETTEI_PARITY").unwrap_or("/tmp/settei-parity".into()));
    dir.join("sam.json").exists().then_some(dir)
}

fn sam_models() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../models/sam21-tiny")
}

fn numbers(text: &str) -> Vec<usize> {
    text.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).map(|s| s.parse().unwrap()).collect()
}

#[test]
fn encoder_resize_matches_opencv() {
    let Some(dir) = parity_dir() else { return eprintln!("skipped: run tools/parity/sam_vectors.py first") };
    let n = numbers(&std::fs::read_to_string(dir.join("sam.json")).unwrap());
    let rgb = std::fs::read(dir.join("sam-rgb.bin")).unwrap();
    let want = std::fs::read(dir.join("sam-resized.bin")).unwrap();
    let got = resize_linear_u8(&rgb, 3, (n[0], n[1]), (1024, 1024));
    let off: Vec<i32> = got.iter().zip(&want).map(|(&a, &b)| i32::from(a) - i32::from(b)).filter(|d| *d != 0).collect();
    let worst = off.iter().map(|d| d.abs()).max().unwrap_or(0);
    assert!(worst <= 1 && off.len() * 1000 < want.len(), "{} bytes differ, worst by {worst}", off.len());
}

#[test]
#[ignore = "needs the Segment Anything models in models/"]
fn masks_match_python_engine() {
    let Some(dir) = parity_dir() else { return eprintln!("skipped: run tools/parity/sam_vectors.py first") };
    assert!(find_models(&sam_models()).is_ok(), "Segment Anything models missing");
    let n = numbers(&std::fs::read_to_string(dir.join("sam.json")).unwrap());
    let (size, limit, clicks) = ((n[0], n[1]), n[2], &n[3..]);
    let mut sam = Sam::load(&sam_models()).unwrap();
    sam.set_image(&std::fs::read(dir.join("sam-rgb.bin")).unwrap(), size).unwrap();
    for (k, click) in clicks.chunks(2).enumerate() {
        let want = std::fs::read(dir.join(format!("sam-click{k}.bin"))).unwrap();
        let guesses = sam.predict(&[([click[0] as f32, click[1] as f32], PointLabel::OnObject)], Some(limit)).unwrap();
        let got = &guesses[0].mask;
        let both = got.iter().zip(&want).filter(|(g, w)| **g && **w == 1).count();
        let either = got.iter().zip(&want).filter(|(g, w)| **g || **w == 1).count();
        let iou = both as f64 / either.max(1) as f64;
        eprintln!("click {k} at {click:?}: IoU {iou:.4}, {} vs {} px", guesses[0].pixel_count, either);
        assert!(iou > 0.98, "click {k}: IoU {iou}");
    }
}
