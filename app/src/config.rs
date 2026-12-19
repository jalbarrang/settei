use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use settei_core::download::ModelPackage;

const SETTINGS_FILE: &str = "settings.json";
const LAYER_MODEL_SUBFOLDER: &str = "i-see-through";
const SELECTION_MODEL_SUBFOLDER: &str = "sam21-tiny";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelFolders {
    pub layers: Option<PathBuf>,
    pub selection: Option<PathBuf>,
}

/// Everything Settei keeps between runs, written to `settings.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(flatten)]
    pub models: ModelFolders,
    #[serde(default)]
    pub recent_projects: Vec<PathBuf>,
}

impl Settings {
    pub fn load() -> Settings {
        settings_dir()
            .and_then(|dir| std::fs::read(dir.join(SETTINGS_FILE)).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let dir = settings_dir().ok_or("cannot find a folder for Settei's settings")?;
        std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
        let json = serde_json::to_vec_pretty(self).map_err(|error| error.to_string())?;
        std::fs::write(dir.join(SETTINGS_FILE), json).map_err(|error| error.to_string())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelKind {
    Layers,
    Selection,
}

impl ModelKind {
    pub fn package(self) -> ModelPackage {
        match self {
            Self::Layers => ModelPackage::ISeeThrough,
            Self::Selection => ModelPackage::Sam21Tiny,
        }
    }

    pub fn subfolder(self) -> &'static str {
        match self {
            Self::Layers => LAYER_MODEL_SUBFOLDER,
            Self::Selection => SELECTION_MODEL_SUBFOLDER,
        }
    }
}

pub fn managed_model_folder(kind: ModelKind) -> PathBuf {
    let base = std::env::var_os("SETTEI_MODELS")
        .map(PathBuf::from)
        .or_else(|| settings_dir().map(|dir| dir.join("models")))
        .unwrap_or_else(default_models_dir);
    base.join(kind.subfolder())
}

fn default_models_dir() -> PathBuf {
    std::env::var_os("SETTEI_MODELS")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../models"))
}

fn settings_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("SETTEI_SETTINGS_DIR") {
        return Some(PathBuf::from(dir));
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        home.map(|home| home.join("Library/Application Support/Settei"))
    } else if cfg!(target_os = "windows") {
        std::env::var_os("APPDATA").map(|dir| PathBuf::from(dir).join("Settei"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| home.map(|home| home.join(".config"))).map(|dir| dir.join("settei"))
    }
}

impl ModelFolders {
    pub fn folder(&self, kind: ModelKind) -> PathBuf {
        match kind {
            ModelKind::Layers => self.layers.clone().unwrap_or_else(|| default_models_dir().join(LAYER_MODEL_SUBFOLDER)),
            ModelKind::Selection => self.selection.clone().unwrap_or_else(|| default_models_dir().join(SELECTION_MODEL_SUBFOLDER)),
        }
    }

    pub fn set(&mut self, kind: ModelKind, folder: PathBuf) {
        match kind {
            ModelKind::Layers => self.layers = Some(folder),
            ModelKind::Selection => self.selection = Some(folder),
        }
    }

    pub fn clear(&mut self, kind: ModelKind) {
        match kind {
            ModelKind::Layers => self.layers = None,
            ModelKind::Selection => self.selection = None,
        }
    }

    pub fn is_chosen(&self, kind: ModelKind) -> bool {
        match kind {
            ModelKind::Layers => self.layers.is_some(),
            ModelKind::Selection => self.selection.is_some(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_folder_wins_over_the_default() {
        let mut folders = ModelFolders::default();
        assert!(folders.folder(ModelKind::Layers).ends_with(LAYER_MODEL_SUBFOLDER));
        folders.set(ModelKind::Selection, PathBuf::from("/models/sam2.1-large"));
        assert_eq!(folders.folder(ModelKind::Selection), PathBuf::from("/models/sam2.1-large"));
        assert!(folders.is_chosen(ModelKind::Selection));
        folders.clear(ModelKind::Selection);
        assert!(!folders.is_chosen(ModelKind::Selection));
        assert!(folders.folder(ModelKind::Selection).ends_with(SELECTION_MODEL_SUBFOLDER));
        let json = serde_json::to_string(&folders).unwrap();
        assert_eq!(serde_json::from_str::<ModelFolders>(&json).unwrap(), folders);
    }

    #[test]
    fn settings_read_old_files_without_recent_projects() {
        let old = r#"{"layers":"/models/layers","selection":null}"#;
        let settings: Settings = serde_json::from_str(old).unwrap();
        assert_eq!(settings.models.layers, Some(PathBuf::from("/models/layers")));
        assert!(settings.recent_projects.is_empty());
    }
}
