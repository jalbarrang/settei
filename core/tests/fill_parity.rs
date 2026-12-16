#![allow(clippy::unwrap_used, reason = "test helpers stop on a broken fixture")]

use std::path::{Path, PathBuf};

use settei_core::cleanup::solid;
use settei_core::fill::{FillOutcome, HiddenPartPainter, fill_hidden_parts};
use settei_core::onnx::Error;
use settei_core::project::load_layer_folder;

struct SavedAnswers {
    folder: PathBuf,
}

impl HiddenPartPainter for SavedAnswers {
    fn paint(&self, prompt: &str, _picture_png: &[u8]) -> Result<Vec<u8>, Error> {
        let tag = prompt.split("except the character's ").nth(1).and_then(|r| r.split('.').next()).ok_or("no tag in prompt")?;
        Ok(std::fs::read(self.folder.join(format!("{}-out.png", tag.replace(' ', "-"))))?)
    }
}

fn rudolf() -> Option<(PathBuf, PathBuf, PathBuf)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out/layers");
    let clean = root.join("symboli-rudolf-clean");
    let python = root.join("symboli-rudolf-nb");
    let answers = python.join("nb");
    answers.join("back-hair-out.png").exists().then_some((clean, python, answers))
}

#[test]
fn fill_with_saved_answers_stays_close_to_python_fill() {
    let Some((clean, python, answers)) = rudolf() else { return eprintln!("skipped: needs the saved Rudolf Nano Banana run") };
    let project = std::env::temp_dir().join(format!("settei-fill-parity-{}.settei", std::process::id()));
    std::fs::create_dir_all(project.join("export")).unwrap();
    for file in ["layers.json", "layers.zip"] {
        std::fs::copy(clean.join(file), project.join("export").join(file)).unwrap();
    }
    let tags = vec!["back hair".to_string(), "topwear".to_string()];
    let summary = fill_hidden_parts(&project, &tags, &SavedAnswers { folder: answers }, &|_| {}).unwrap();
    let (_, ours) = load_layer_folder(&summary.folder).unwrap();
    let (_, theirs) = load_layer_folder(&python).unwrap();
    for outcome in &summary.layers {
        eprintln!("{outcome:?}");
        let FillOutcome::Filled { tag, added_px, .. } = outcome else { panic!("{outcome:?}") };
        let mine = solid(&ours.iter().find(|(t, _)| t == tag).unwrap().1);
        let python_layer = solid(&theirs.iter().find(|(t, _)| t == tag).unwrap().1);
        let differing = mine.zip_with(&python_layer, |a, b| a != b).count();
        eprintln!("{tag}: added {added_px} px, {differing} solid px differ from the Python fill ({} px)", python_layer.count());
        assert!(differing * 20 < python_layer.count(), "{tag}: {differing} px differ");
    }
    assert!(summary.folder.join("nb/back-hair-aligned.png").exists());
    std::fs::remove_dir_all(&project).unwrap();
}
