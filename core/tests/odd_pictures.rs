#![allow(clippy::unwrap_used, reason = "test helpers stop on a broken fixture")]

use std::path::{Path, PathBuf};

use settei_core::picture::{Rgba, load_picture, save_png};
use settei_core::split::{SplitModels, model_canvas, find_models, split_picture};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("settei-odd-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn teio() -> Option<Rgba> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../input/tokai-teio.png");
    path.exists().then(|| load_picture(&path).unwrap())
}

#[test]
fn a_fully_transparent_picture_is_refused_with_a_clear_message() {
    let error = model_canvas(&Rgba::new(64, 64)).unwrap_err().to_string();
    assert!(error.contains("transparent"), "{error}");
}

#[test]
fn a_file_that_is_not_a_picture_is_refused() {
    let dir = scratch("text");
    let path = dir.join("notes.png");
    std::fs::write(&path, "not a picture").unwrap();
    assert!(load_picture(&path).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_busy_opaque_background_is_refused_with_a_clear_message() {
    let mut picture = Rgba::new(40, 40);
    for (i, p) in picture.pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        *p = [(i * 37 % 256) as u8, (i * 91 % 256) as u8, (i * 53 % 256) as u8, 255];
    }
    let error = settei_core::background::remove_plain_background(&picture).unwrap_err().to_string();
    assert!(error.contains("plain"), "{error}");
}

#[test]
#[ignore = "needs the i-See-through models and the Teio picture"]
fn an_opaque_jpeg_splits_with_its_background_cut() {
    let Some(picture) = teio() else { return };
    assert!(find_models(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../models/i-see-through")).is_ok());
    let mut flat = picture;
    for p in flat.pixels.as_chunks_mut::<4>().0 {
        let a = f32::from(p[3]) / 255.0;
        for c in &mut p[..3] {
            *c = (f32::from(*c) * a + 255.0 * (1.0 - a)) as u8;
        }
        p[3] = 255;
    }
    let dir = scratch("jpeg");
    let png = dir.join("flat.png");
    save_png(&png, &flat).unwrap();
    let jpeg = dir.join("flat.jpg");
    image::open(&png).unwrap().to_rgb8().save(&jpeg).unwrap();
    let loaded = load_picture(&jpeg).unwrap();
    assert!(loaded.pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
    let mut models = SplitModels::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../models/i-see-through")).unwrap();
    let split = split_picture(&mut models, &loaded).unwrap();
    let tags: Vec<&str> = split.layers.iter().map(|(t, _)| t.as_str()).collect();
    eprintln!("canvas {:?}, layers {tags:?}", split.canvas.size());
    let owners = settei_core::cleanup::owners(&split.layers);
    let visible = (0..split.canvas.pixel_count()).filter(|&i| split.canvas.alpha(i) > 128).count();
    let unowned = (0..owners.len()).filter(|&i| owners[i] < 0 && split.canvas.alpha(i) > 128).count();
    eprintln!("{unowned} of {visible} visible pixels belong to no layer");
    assert!(unowned * 10 < visible, "the background was not cut: {unowned} of {visible}");
    assert!(tags.contains(&"face") && tags.contains(&"front hair"), "{tags:?}");
    std::fs::remove_dir_all(dir).unwrap();
}
