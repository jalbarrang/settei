use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use ort::environment::Environment;
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;
use ort::logging::LogLevel;

pub type Error = Box<dyn std::error::Error + Send + Sync>;

static ENVIRONMENT: OnceLock<Environment> = OnceLock::new();

fn environment() -> Result<&'static Environment, Error> {
    if let Some(environment) = ENVIRONMENT.get() {
        return Ok(environment);
    }
    let built = ort::init().with_name("settei").build()?;
    Ok(ENVIRONMENT.get_or_init(|| built))
}

pub fn load_model(path: &Path, threads: usize) -> Result<Session, Error> {
    let session = Session::builder(environment()?)?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|e| e.to_string())?
        .with_intra_threads(threads.max(1))
        .map_err(|e| e.to_string())?
        .with_log_level(LogLevel::Error)
        .map_err(|e| e.to_string())?
        .commit_from_file(path)
        .map_err(|e| format!("cannot load {}: {e}", path.display()))?;
    Ok(session)
}

pub struct Interface<'a> {
    pub model: &'a str,
    pub inputs: &'a [&'a str],
    pub outputs: &'a [&'a str],
}

pub fn find_model_file(folder: &Path, word: &str) -> Result<PathBuf, Error> {
    let onnx_files_in = |dir: &Path| -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
        entries.flatten().map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|e| e == "onnx")).collect()
    };
    let subfolders = std::fs::read_dir(folder)
        .map_err(|error| format!("cannot read the model folder {}: {error}", folder.display()))?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir());
    let mut found: Vec<PathBuf> = onnx_files_in(folder)
        .into_iter()
        .chain(subfolders.flat_map(|dir| onnx_files_in(&dir)))
        .filter(|path| path.file_stem().is_some_and(|stem| stem.to_string_lossy().to_lowercase().contains(word)))
        .collect();
    found.sort();
    match found.as_slice() {
        [] => Err(format!("no .onnx file with \"{word}\" in its name in {}", folder.display()).into()),
        [one] => Ok(one.clone()),
        many => Err(format!(
            "more than one .onnx file with \"{word}\" in its name in {}: {}. Choose a folder with one model of each kind.",
            folder.display(),
            many.iter().map(|path| path.display().to_string()).collect::<Vec<_>>().join(", ")
        )
        .into()),
    }
}

pub fn load_checked_model(path: &Path, interface: &Interface, threads: usize) -> Result<Session, Error> {
    let session = load_model(path, threads)?;
    let missing = |wanted: &[&str], present: Vec<&str>| -> Vec<String> {
        wanted.iter().filter(|name| !present.contains(name)).map(|name| (*name).to_string()).collect()
    };
    let missing_inputs = missing(interface.inputs, session.inputs().iter().map(ort::value::Outlet::name).collect());
    let missing_outputs = missing(interface.outputs, session.outputs().iter().map(ort::value::Outlet::name).collect());
    if missing_inputs.is_empty() && missing_outputs.is_empty() {
        return Ok(session);
    }
    Err(format!(
        "{} cannot be used as the {} model: it has no {}",
        path.display(),
        interface.model,
        missing_inputs.iter().map(|name| format!("input \"{name}\"")).chain(missing_outputs.iter().map(|name| format!("output \"{name}\""))).collect::<Vec<_>>().join(", ")
    )
    .into())
}

pub fn default_threads() -> usize {
    std::thread::available_parallelism().map(std::num::NonZero::get).unwrap_or(4).min(8)
}
