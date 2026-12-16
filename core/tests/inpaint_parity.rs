#![allow(clippy::unwrap_used, reason = "test helpers stop on a broken fixture")]

use std::path::PathBuf;
use std::time::Instant;

use settei_core::inpaint::inpaint_telea;

fn parity_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var("SETTEI_PARITY").unwrap_or("/tmp/settei-parity".into()));
    dir.join("inpaint.json").exists().then_some(dir)
}

#[test]
fn telea_matches_opencv() {
    let Some(dir) = parity_dir() else { return eprintln!("skipped: run tools/parity/inpaint_vectors.py first") };
    let text = std::fs::read_to_string(dir.join("inpaint.json")).unwrap();
    let sizes: Vec<usize> = text.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).map(|s| s.parse().unwrap()).collect();
    for (k, size) in sizes.chunks(2).enumerate() {
        let (width, height) = (size[0], size[1]);
        let mut rgb = std::fs::read(dir.join(format!("inpaint{k}-rgb.bin"))).unwrap();
        let unknown: Vec<bool> = std::fs::read(dir.join(format!("inpaint{k}-known.bin"))).unwrap().iter().map(|&v| v == 0).collect();
        let want = std::fs::read(dir.join(format!("inpaint{k}-want.bin"))).unwrap();
        let started = Instant::now();
        inpaint_telea(&mut rgb, width, height, &unknown, 5);
        let differing = rgb.iter().zip(&want).filter(|(a, b)| a != b).count();
        let worst = rgb.iter().zip(&want).map(|(&a, &b)| (i32::from(a) - i32::from(b)).abs()).max().unwrap_or(0);
        eprintln!("case {k}: {differing} of {} bytes differ, worst by {worst}, {:.2} s", want.len(), started.elapsed().as_secs_f64());
        assert!(differing * 1000 <= want.len(), "case {k}: {differing} bytes differ");
    }
}
