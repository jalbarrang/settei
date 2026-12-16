#![allow(clippy::unwrap_used, reason = "test helpers stop on a broken fixture")]

use std::path::{Path, PathBuf};
use std::time::Instant;

use settei_core::picture::{Rgba, load_picture};
use settei_core::split::{SplitModels, model_canvas, find_models, split_picture};

fn parity_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var("SETTEI_PARITY").unwrap_or("/tmp/settei-parity".into())).join("split");
    dir.join("split.json").exists().then_some(dir)
}

fn split_models() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../models/i-see-through")
}

struct Reference {
    image: PathBuf,
    tags: Vec<String>,
}

fn reference(dir: &Path) -> Reference {
    let text = std::fs::read_to_string(dir.join("split.json")).unwrap();
    let quoted: Vec<&str> = text.split('"').skip(1).step_by(2).collect();
    let image = PathBuf::from(quoted[1]);
    let tags = quoted[3..].iter().map(std::string::ToString::to_string).collect();
    Reference { image, tags }
}

fn mean_difference(a: &Rgba, b: &Rgba) -> f64 {
    a.pixels.iter().zip(&b.pixels).map(|(&x, &y)| f64::from((i32::from(x) - i32::from(y)).abs())).sum::<f64>() / a.pixels.len() as f64
}

struct SolidOverlap {
    differing: usize,
    either: usize,
}

fn solid_overlap(a: &Rgba, b: &Rgba) -> SolidOverlap {
    let (mut differing, mut either) = (0usize, 0usize);
    for i in 0..a.pixel_count() {
        let (x, y) = (a.alpha(i) > 127, b.alpha(i) > 127);
        differing += usize::from(x != y);
        either += usize::from(x || y);
    }
    SolidOverlap { differing, either }
}

#[test]
fn model_canvas_matches_python() {
    let Some(dir) = parity_dir() else { return eprintln!("skipped: run tools/parity/split_vectors.py first") };
    let reference = reference(&dir);
    let canvas = model_canvas(&load_picture(&reference.image).unwrap()).unwrap();
    let want = load_picture(&dir.join("canvas.png")).unwrap();
    assert_eq!(canvas.size(), want.size());
    assert_eq!(mean_difference(&canvas, &want), 0.0, "canvas pixels differ");
}

#[test]
#[ignore = "needs the i-See-through models in models/"]
fn layers_match_python_split() {
    let Some(dir) = parity_dir() else { return eprintln!("skipped: run tools/parity/split_vectors.py first") };
    assert!(find_models(&split_models()).is_ok(), "i-See-through models missing");
    let reference = reference(&dir);
    let mut models = SplitModels::load(&split_models()).unwrap();
    let started = Instant::now();
    let split = split_picture(&mut models, &load_picture(&reference.image).unwrap()).unwrap();
    eprintln!("split took {:.1} s", started.elapsed().as_secs_f64());
    let tags: Vec<&str> = split.layers.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(tags, reference.tags.iter().map(String::as_str).collect::<Vec<_>>());
    for (tag, layer) in &split.layers {
        let want = load_picture(&dir.join(format!("{tag}.png"))).unwrap();
        let (overlap, diff) = (solid_overlap(layer, &want), mean_difference(layer, &want));
        eprintln!("{tag:>12}: {} of {} solid px differ, mean byte difference {diff:.3}", overlap.differing, overlap.either);
        let allowed = (overlap.either / 50).max(20);
        assert!(overlap.differing <= allowed && diff < 0.5, "{tag}: {} solid px differ, difference {diff}", overlap.differing);
    }
}
