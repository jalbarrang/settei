#![allow(clippy::unwrap_used, reason = "test helpers stop on a broken fixture")]

use std::path::{Path, PathBuf};

use settei_core::{sam, split};

fn folder_with(name: &str, files: &[&str]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("settei-models-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for file in files {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"").unwrap();
    }
    dir
}

#[test]
fn model_files_are_found_by_name_in_the_folder_or_one_level_down() {
    let dir = folder_with("found", &["v2/body.onnx", "v2/head.onnx", "v2/refiner.onnx", "README.md"]);
    let files = split::find_models(&dir).unwrap();
    assert!(files.refiner.ends_with("v2/refiner.onnx"));
    let dir = folder_with("sam", &["sam2.1_hiera_large.encoder.onnx", "sam2.1_hiera_large.decoder.onnx"]);
    assert!(sam::find_models(&dir).unwrap().decoder.ends_with("sam2.1_hiera_large.decoder.onnx"));
}

#[test]
fn a_missing_or_doubled_model_file_is_explained() {
    let missing = split::find_models(&folder_with("missing", &["body.onnx", "head.onnx"])).err().unwrap().to_string();
    assert!(missing.contains("\"refiner\""), "{missing}");
    let twice = sam::find_models(&folder_with("twice", &["tiny.encoder.onnx", "large.encoder.onnx", "large.decoder.onnx"]))
        .err()
        .unwrap()
        .to_string();
    assert!(twice.contains("more than one"), "{twice}");
}

#[test]
#[ignore = "needs the Segment Anything and i-See-through models"]
fn a_model_of_the_wrong_kind_is_refused_by_its_inputs() {
    let models = Path::new(env!("CARGO_MANIFEST_DIR")).join("../models");
    let sam_files = sam::find_models(&models.join("sam21-tiny")).unwrap();
    let dir = folder_with("wrong", &["head.onnx", "refiner.onnx"]);
    std::fs::copy(&sam_files.decoder, dir.join("body.onnx")).unwrap();
    std::fs::copy(models.join("i-see-through/head.onnx"), dir.join("head.onnx")).unwrap();
    std::fs::copy(models.join("i-see-through/refiner.onnx"), dir.join("refiner.onnx")).unwrap();
    let error = split::SplitModels::load(&dir).err().unwrap().to_string();
    assert!(error.contains("cannot be used as the i-See-through body model") && error.contains("\"src\""), "{error}");
    std::fs::remove_dir_all(dir).unwrap();
}
