#![allow(clippy::unwrap_used, reason = "test helpers stop on a broken fixture")]

use std::path::{Path, PathBuf};
use std::time::Instant;

use settei_core::picture::Rgba;
use settei_core::project::{export_project, load_layer_folder};

fn parity_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var("SETTEI_PARITY").unwrap_or("/tmp/settei-parity".into()));
    dir.join("export-python.json").exists().then_some(dir)
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn number_after(text: &str, key: &str) -> usize {
    let rest = &text[text.find(&format!("\"{key}\"")).unwrap() + key.len() + 3..];
    rest.trim_start().split(|c: char| !c.is_ascii_digit()).next().unwrap().parse().unwrap()
}

fn differing_pixels(a: &Rgba, b: &Rgba) -> usize {
    a.pixels.as_chunks::<4>().0.iter().zip(b.pixels.as_chunks::<4>().0.iter()).filter(|(x, y)| x != y).count()
}

#[test]
fn export_matches_python_engine() {
    let Some(dir) = parity_dir() else { return eprintln!("skipped: run tools/parity/export_vectors.py first") };
    let project = std::env::temp_dir().join(format!("settei-export-parity-{}.settei", std::process::id()));
    if project.exists() {
        std::fs::remove_dir_all(&project).unwrap();
    }
    copy_tree(&dir.join("export-input.settei"), &project);
    let started = Instant::now();
    let summary = export_project(&project).unwrap();
    eprintln!("export took {:.2} s: {summary:?}", started.elapsed().as_secs_f64());
    let python = std::fs::read_to_string(dir.join("export-python.json")).unwrap();
    let (_, want) = load_layer_folder(&dir.join("export-python.settei/export")).unwrap();
    let (_, got) = load_layer_folder(&summary.folder).unwrap();
    assert_eq!(got.iter().map(|(t, _)| t).collect::<Vec<_>>(), want.iter().map(|(t, _)| t).collect::<Vec<_>>());
    let mut total = 0;
    for ((tag, a), (_, b)) in got.iter().zip(&want) {
        let differing = differing_pixels(a, b);
        total += differing;
        eprintln!("{tag:>12}: {differing} pixels differ");
    }
    eprintln!("python: {python}");
    let psd = std::fs::read(summary.folder.join("layers.psd")).unwrap();
    std::fs::copy(summary.folder.join("layers.psd"), dir.join("export-rust.psd")).unwrap();
    assert_eq!(&psd[..4], b"8BPS");
    std::fs::remove_dir_all(&project).unwrap();
    for key in ["layers", "holes_px", "outline_px_moved", "holes_filled_px"] {
        let rust = match key {
            "layers" => summary.layers,
            "holes_px" => summary.holes_px,
            "outline_px_moved" => summary.outline_px_moved,
            _ => summary.holes_filled_px,
        };
        assert_eq!(rust, number_after(&python, key), "{key}");
    }
    assert_eq!(summary.wrong_px, number_after(&python, "wrong_px"), "wrong_px");
    assert_eq!(total, 0, "{total} layer pixels differ in total");
}
