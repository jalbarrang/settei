use std::path::Path;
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
    let built = ort::init().with_name("peel").build()?;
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

pub fn default_threads() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(8)
}
