#![allow(clippy::unwrap_used, reason = "test helpers stop on a broken fixture")]

use std::path::PathBuf;
use std::time::Instant;

use settei_core::align::{align_answer, warp_rgb};
use settei_core::mask::Mask;

fn parity_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var("SETTEI_PARITY").unwrap_or("/tmp/settei-parity".into()));
    dir.join("align.json").exists().then_some(dir)
}

fn mean_difference_on(a: &[u8], b: &[u8], mask: &Mask) -> f64 {
    let (mut total, mut count) = (0f64, 0usize);
    for i in 0..mask.width * mask.height {
        if mask.get(i) {
            total += (0..3).map(|c| (f64::from(a[i * 3 + c]) - f64::from(b[i * 3 + c])).abs()).sum::<f64>() / 3.0;
            count += 1;
        }
    }
    total / count.max(1) as f64
}

#[test]
fn line_up_matches_sift_result() {
    let Some(dir) = parity_dir() else { return eprintln!("skipped: run tools/parity/align_vectors.py first") };
    let text = std::fs::read_to_string(dir.join("align.json")).unwrap();
    let sizes: Vec<usize> = text
        .split("\"size\": [")
        .skip(1)
        .flat_map(|s| s.split(']').next().unwrap().split(", ").map(|n| n.parse().unwrap()).collect::<Vec<usize>>())
        .collect();
    for (k, size) in sizes.chunks(2).enumerate() {
        let (width, height) = (size[0], size[1]);
        let read = |suffix: &str| std::fs::read(dir.join(format!("align{k}-{suffix}.bin"))).unwrap();
        let (reference, answer, sift) = (read("ref"), read("got"), read("sift"));
        let seen = Mask { width, height, bits: read("seen").iter().map(|&v| v != 0).collect() };
        let started = Instant::now();
        let alignment = align_answer(&reference, &answer, width, height, &seen).unwrap();
        let warped = warp_rgb(&answer, width, height, &alignment.transform);
        let everywhere = Mask::from_fn(width, height, |_| true);
        let ours = mean_difference_on(&warped, &reference, &seen);
        let theirs = mean_difference_on(&sift, &reference, &seen);
        let between = mean_difference_on(&warped, &sift, &everywhere);
        eprintln!(
            "case {k}: {:?}, error {:.2}; on seen: ours {ours:.2} vs SIFT {theirs:.2}; ours vs SIFT everywhere {between:.2}; {:.2} s",
            alignment.transform,
            alignment.mean_error,
            started.elapsed().as_secs_f64()
        );
        assert!(ours <= theirs + 1.0, "case {k}: our line-up is worse than SIFT");
        assert!(between < 8.0, "case {k}: our line-up lands far from SIFT's");
    }
}
