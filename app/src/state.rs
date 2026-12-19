use std::collections::{BTreeSet, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};

use rune::{Pixels, TextEdit, Waker};
use settei_core::download::{DownloadProgress, catalog_entry, download_package};
use settei_core::fill::FillOutcome;

use crate::config::{ModelFolders, ModelKind, Settings, managed_model_folder};
use crate::doc::{Brush, BrushMode, Doc, LayerId, LayerStackDirection, PixelRect, SoftStroke};
use crate::engine::{Engine, EngineReply, EngineRequest, EngineResult};
use crate::render::{self, RenderLook, View};

pub const KEYCHAIN_SERVICE_NAME: &str = "dev.settei.fal";
pub const MIN_ZOOM: f32 = 0.1;
pub const MAX_ZOOM: f32 = 16.0;
const ZOOM_STEP_FACTOR: f32 = 1.25;
const BRUSH_SIZE_STEP_FACTOR: f32 = 1.25;
const MIN_BRUSH_RADIUS: f32 = 1.0;
const MAX_BRUSH_RADIUS: f32 = 120.0;
const MIN_BRUSH_OPACITY: u8 = 5;
const DEFAULT_BRUSH_OPACITY: u8 = 100;
const DEFAULT_BRUSH_HARDNESS: u8 = 50;
const FIT_MARGIN_POINTS: f32 = 20.0;
const MAX_RECENT_PROJECTS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Select,
    Brush,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionChange {
    Replace,
    Add,
    Remove,
}

#[derive(Clone, Debug, PartialEq)]
pub enum EngineState {
    Starting,
    Ready {
        split_model: Result<(), String>,
        segment_anything: Result<(), String>,
        fal_key_ready: bool,
    },
}

#[derive(Clone, Debug)]
pub enum PendingJob {
    Hello,
    SplitProject { project_dir: PathBuf, archive_file: Option<PathBuf> },
    OpenProject,
    SegmentAnything {
        x: u32,
        y: u32,
        adds_to_selection: bool,
        pick_index: usize,
        replace_previous: bool,
    },
    Export,
    FillHiddenParts,
}

pub struct SelectionPiece {
    pub x: u32,
    pub y: u32,
    pub adds_to_selection: bool,
    pub pick_index: usize,
    pub mask_by_pixel: Vec<bool>,
}

pub struct ExportInfo {
    pub folder: PathBuf,
    pub layer_count: u64,
    pub hole_pixel_count: u64,
    pub off_colour_pixel_count: u64,
}

pub enum LayerNaming {
    NewLayer,
    RenameLayer(LayerId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadConfirmation {
    One(ModelKind),
    AllMissing,
}

enum DownloadUpdate {
    Progress(DownloadProgress),
    Done(Result<(), String>),
}

pub struct ActiveModelDownload {
    pub current_kind: ModelKind,
    pub remaining: Vec<ModelKind>,
    pub destination: PathBuf,
    pub progress: Option<DownloadProgress>,
    cancelled: Arc<AtomicBool>,
    updates: Receiver<DownloadUpdate>,
}

impl ActiveModelDownload {
    pub fn cancel_requested(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AfterSave {
    Save,
    OpenPending,
    Split,
    Export,
    FillHiddenParts,
}

struct ActiveStroke {
    last_point: [f32; 2],
    mode: BrushMode,
    soft: Option<SoftStroke>,
}

pub struct State {
    pub waker: Option<Waker>,
    pub engine: Option<Engine>,
    pub engine_state: EngineState,
    pub pending_jobs: HashMap<u64, PendingJob>,
    pub working_message: Option<String>,
    pub error_message: Option<String>,
    pub notice_message: Option<String>,

    pub doc: Option<Doc>,
    pub display_image: Pixels,
    render_buffer: Vec<u8>,
    pub selection_model_ready: bool,

    pub tool: Tool,
    pub view: View,
    pub brush_radius: f32,
    pub brush_opacity: u8,
    pub brush_hardness: u8,
    pub active_layer: Option<LayerId>,
    pub zoom: f32,
    pub pan: [f32; 2],
    pub viewport_size: [f32; 2],
    pub fit_pending: bool,
    pub hovered_image_point: Option<[f32; 2]>,
    pub selection_pieces: Vec<SelectionPiece>,
    pub selection_mask: Option<Vec<bool>>,
    active_stroke: Option<ActiveStroke>,
    pub pan_start: [f32; 2],

    pub layer_naming: Option<LayerNaming>,
    pub layer_name_edit: TextEdit,
    pub split_panel_open: bool,
    pub settings_open: bool,
    pub download_confirmation: Option<DownloadConfirmation>,
    pub active_download: Option<ActiveModelDownload>,
    engine_restart_pending: bool,
    pub fal_key_edit: TextEdit,
    pub has_fal_key: bool,
    pub model_folders: ModelFolders,
    pub recent_projects: Vec<PathBuf>,
    pub pending_open: Option<PathBuf>,

    pub export_summary: Option<ExportInfo>,
    pub fill_layer_names: BTreeSet<String>,
    pub filled_folder: Option<PathBuf>,
}

impl Default for State {
    fn default() -> Self {
        let settings = Settings::load();
        State {
            waker: None,
            engine: None,
            engine_state: EngineState::Starting,
            pending_jobs: HashMap::new(),
            working_message: None,
            error_message: None,
            notice_message: None,
            doc: None,
            display_image: Pixels::new(),
            render_buffer: Vec::new(),
            selection_model_ready: false,
            tool: Tool::Select,
            view: View::AllLayers,
            brush_radius: 6.0,
            brush_opacity: DEFAULT_BRUSH_OPACITY,
            brush_hardness: DEFAULT_BRUSH_HARDNESS,
            active_layer: None,
            zoom: 1.0,
            pan: [0.0, 0.0],
            viewport_size: [800.0, 600.0],
            fit_pending: false,
            hovered_image_point: None,
            selection_pieces: Vec::new(),
            selection_mask: None,
            active_stroke: None,
            pan_start: [0.0, 0.0],
            layer_naming: None,
            layer_name_edit: TextEdit::default(),
            split_panel_open: false,
            settings_open: false,
            download_confirmation: None,
            active_download: None,
            engine_restart_pending: false,
            fal_key_edit: TextEdit::default(),
            has_fal_key: false,
            model_folders: settings.models,
            recent_projects: settings
                .recent_projects
                .into_iter()
                .filter(|path| Doc::is_project(path))
                .take(MAX_RECENT_PROJECTS)
                .collect(),
            pending_open: None,
            export_summary: None,
            fill_layer_names: BTreeSet::new(),
            filled_folder: None,
        }
    }
}

fn replace_folder(source: &Path, destination: &Path) -> std::io::Result<()> {
    let parent = destination.parent().ok_or_else(|| std::io::Error::other("folder has no parent"))?;
    let name = destination.file_name().ok_or_else(|| std::io::Error::other("folder has no name"))?;
    let mut staging_name = std::ffi::OsString::from(".");
    staging_name.push(name);
    staging_name.push(".new");
    let staging = parent.join(staging_name);
    if staging.exists() {
        std::fs::remove_dir_all(&staging)?;
    }
    copy_dir_contents(source, &staging)?;
    if destination.exists() {
        std::fs::remove_dir_all(destination)?;
    }
    std::fs::rename(&staging, destination)?;
    Ok(())
}

fn copy_dir_contents(source: &Path, destination: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(destination)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let target = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_contents(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

pub fn format_download_status(title: &str, progress: &DownloadProgress) -> String {
    let downloaded_mb = progress.downloaded_bytes as f64 / (1024.0 * 1024.0);
    let step = if progress.file_count > 1 {
        format!(" ({}/{})", progress.file_index + 1, progress.file_count)
    } else {
        String::new()
    };
    match progress.total_bytes {
        Some(total) if total > 0 => {
            let total_mb = total as f64 / (1024.0 * 1024.0);
            format!("Downloading {title}{step}: {} ({downloaded_mb:.1} / {total_mb:.1} MB)", progress.file_name)
        }
        _ => format!("Downloading {title}{step}: {} ({downloaded_mb:.1} MB)", progress.file_name),
    }
}

pub fn stored_fal_key() -> Option<String> {
    let from_keychain = rune::credentials::Credentials::system()
        .read(KEYCHAIN_SERVICE_NAME)
        .ok()
        .flatten()
        .and_then(|credentials| String::from_utf8(credentials.secret().to_vec()).ok());
    from_keychain
        .or_else(|| std::env::var("FAL_KEY").or_else(|_| std::env::var("FAL_API_KEY")).ok())
        .filter(|key| !key.trim().is_empty())
}

impl State {
    pub fn start_engine(&mut self) {
        self.engine = None;
        self.pending_jobs.clear();
        self.selection_model_ready = false;
        self.engine_state = EngineState::Starting;
        let key = stored_fal_key();
        self.has_fal_key = key.is_some();
        let waker = self.waker.clone();
        let on_reply = move || {
            if let Some(waker) = &waker {
                waker();
            }
        };
        self.engine = Some(Engine::spawn(self.model_folders.clone(), key, on_reply));
        self.send_engine_request(EngineRequest::Hello, PendingJob::Hello);
        if let Some(image) = self.doc.as_ref().map(Doc::engine_image_path) {
            self.send_engine_request(EngineRequest::Open { image }, PendingJob::OpenProject);
        }
    }

    fn send_engine_request(&mut self, request: EngineRequest, job: PendingJob) {
        if let Some(engine) = &mut self.engine {
            let request_id = engine.send(request);
            self.pending_jobs.insert(request_id, job);
        }
    }

    pub fn is_busy(&self) -> bool {
        self.pending_jobs
            .values()
            .any(|job| {
                matches!(
                    job,
                    PendingJob::SplitProject { .. }
                        | PendingJob::Export
                        | PendingJob::FillHiddenParts
                )
            })
    }

    pub fn process_engine_replies(&mut self) -> bool {
        let mut replies = Vec::new();
        if let Some(engine) = &self.engine {
            while let Ok(reply) = engine.replies.try_recv() {
                replies.push(reply);
            }
        }
        let mut changed = !replies.is_empty();
        for reply in replies {
            match reply {
                EngineReply::Progress { text } => self.working_message = Some(text),
                EngineReply::Done { request_id, result } => {
                    let Some(job) = self.pending_jobs.remove(&request_id) else { continue };
                    if !self.is_busy() && self.active_download.is_none() {
                        self.working_message = None;
                    }
                    match result {
                        Ok(result) => self.finish_job(job, result),
                        Err(error) => self.error_message = Some(error),
                    }
                }
            }
        }
        if self.process_download_updates() {
            changed = true;
        }
        if self.engine_restart_pending && !self.is_busy() {
            self.engine_restart_pending = false;
            self.start_engine();
            changed = true;
        }
        changed
    }

    fn process_download_updates(&mut self) -> bool {
        let mut updates = Vec::new();
        if let Some(active) = &self.active_download {
            while let Ok(update) = active.updates.try_recv() {
                updates.push(update);
            }
        }
        if updates.is_empty() {
            return false;
        }
        for update in updates {
            match update {
                DownloadUpdate::Progress(progress) => {
                    if let Some(active) = &mut self.active_download {
                        let title = catalog_entry(active.current_kind.package()).title;
                        self.working_message = Some(format_download_status(title, &progress));
                        active.progress = Some(progress);
                    }
                }
                DownloadUpdate::Done(result) => {
                    let Some(finished) = self.active_download.take() else { continue };
                    match result {
                        Ok(()) => {
                            let title = catalog_entry(finished.current_kind.package()).title;
                            self.use_model_folder(finished.current_kind, finished.destination);
                            if finished.cancelled.load(Ordering::Relaxed) {
                                if !self.is_busy() {
                                    self.working_message = None;
                                }
                                self.notice_message = Some(if finished.remaining.is_empty() {
                                    format!("{title} downloaded and ready")
                                } else {
                                    format!("{title} downloaded; remaining downloads cancelled")
                                });
                            } else if !finished.remaining.is_empty() {
                                self.start_model_download_queue(finished.remaining);
                            } else {
                                if !self.is_busy() {
                                    self.working_message = None;
                                }
                                self.notice_message = Some(format!("{title} downloaded and ready"));
                            }
                        }
                        Err(error) => {
                            if !self.is_busy() {
                                self.working_message = None;
                            }
                            if finished.cancelled.load(Ordering::Relaxed) {
                                self.notice_message = Some("Download cancelled".into());
                            } else {
                                self.error_message = Some(format!("Could not download model: {error}"));
                            }
                        }
                    }
                }
            }
        }
        true
    }

    pub fn is_downloading(&self) -> bool {
        self.active_download.is_some()
    }

    pub fn missing_model_kinds(&self) -> Vec<ModelKind> {
        let EngineState::Ready { split_model, segment_anything, .. } = &self.engine_state else {
            return Vec::new();
        };
        let mut missing = Vec::new();
        if segment_anything.is_err() {
            missing.push(ModelKind::Selection);
        }
        if split_model.is_err() {
            missing.push(ModelKind::Layers);
        }
        missing
    }

    pub fn models_to_confirm(&self) -> Vec<ModelKind> {
        match self.download_confirmation {
            Some(DownloadConfirmation::One(kind)) => vec![kind],
            Some(DownloadConfirmation::AllMissing) => self.missing_model_kinds(),
            None => Vec::new(),
        }
    }

    pub fn open_download_confirmation(&mut self, confirmation: DownloadConfirmation) {
        if self.is_downloading() {
            return;
        }
        let kinds = match confirmation {
            DownloadConfirmation::One(kind) => vec![kind],
            DownloadConfirmation::AllMissing => self.missing_model_kinds(),
        };
        if kinds.is_empty() {
            self.notice_message = Some("All models are already installed".into());
            return;
        }
        self.download_confirmation = Some(confirmation);
    }

    pub fn cancel_download_confirmation(&mut self) {
        self.download_confirmation = None;
    }

    pub fn confirm_model_download(&mut self) {
        let kinds = self.models_to_confirm();
        self.download_confirmation = None;
        if !kinds.is_empty() {
            self.start_model_download_queue(kinds);
        }
    }

    pub fn cancel_model_download(&mut self) {
        if let Some(active) = &self.active_download {
            active.cancelled.store(true, Ordering::Relaxed);
            self.working_message = Some("Cancelling download".into());
        }
    }

    fn start_model_download_queue(&mut self, mut kinds: Vec<ModelKind>) {
        if kinds.is_empty() {
            return;
        }
        let current_kind = kinds.remove(0);
        let destination = managed_model_folder(current_kind);
        let cancelled = Arc::new(AtomicBool::new(false));
        let (sender, updates) = channel();
        let thread_destination = destination.clone();
        let thread_cancelled = Arc::clone(&cancelled);
        let waker = self.waker.clone();
        let package = current_kind.package();
        self.error_message = None;
        self.working_message = Some(format!("Downloading {}", catalog_entry(current_kind.package()).title));
        std::thread::spawn(move || {
            let wake = || {
                if let Some(waker) = &waker {
                    waker();
                }
            };
            let on_progress = |progress: DownloadProgress| {
                let _ = sender.send(DownloadUpdate::Progress(progress));
                wake();
            };
            let result = catch_unwind(AssertUnwindSafe(|| {
                download_package(package, &thread_destination, &on_progress, &thread_cancelled)
                    .map_err(|error| error.to_string())
            }))
            .unwrap_or_else(|_| Err("the model download hit an internal error".into()));
            let _ = sender.send(DownloadUpdate::Done(result));
            wake();
        });
        self.active_download = Some(ActiveModelDownload {
            current_kind,
            remaining: kinds,
            destination,
            progress: None,
            cancelled,
            updates,
        });
    }

    fn finish_job(&mut self, job: PendingJob, result: EngineResult) {
        match (job, result) {
            (PendingJob::Hello, EngineResult::Hello { split_model, segment_anything, fal_key_ready }) => {
                self.engine_state = EngineState::Ready { split_model, segment_anything, fal_key_ready };
            }
            (PendingJob::SplitProject { project_dir, archive_file }, EngineResult::Split) => self.finish_split(&project_dir, archive_file),
            (PendingJob::OpenProject, EngineResult::Opened) => self.selection_model_ready = true,
            (
                PendingJob::SegmentAnything { x, y, adds_to_selection, pick_index, replace_previous },
                EngineResult::Selection { mask_by_pixel },
            ) => {
                let Some(doc) = &self.doc else { return };
                if mask_by_pixel.len() != (doc.width * doc.height) as usize {
                    return;
                }
                if replace_previous {
                    self.selection_pieces.pop();
                }
                self.selection_pieces.push(SelectionPiece { x, y, adds_to_selection, pick_index, mask_by_pixel });
                self.rebuild_selection_mask();
            }
            (PendingJob::Export, EngineResult::Exported(mut summary)) => {
                summary.folder = self.publish_result_folder(&summary.folder);
                self.export_summary = Some(ExportInfo {
                    folder: summary.folder,
                    layer_count: summary.layers as u64,
                    hole_pixel_count: summary.holes_px as u64,
                    off_colour_pixel_count: summary.wrong_px as u64,
                });
                self.notice_message = Some("Exported: layers.psd is ready".into());
            }
            (PendingJob::FillHiddenParts, EngineResult::Filled(mut summary)) => {
                let skipped: Vec<String> = summary
                    .layers
                    .iter()
                    .filter_map(|outcome| match outcome {
                        FillOutcome::Skipped { tag, skipped } => Some(format!("{tag} ({skipped})")),
                        FillOutcome::Filled { .. } => None,
                    })
                    .collect();
                summary.folder = self.publish_result_folder(&summary.folder);
                self.filled_folder = Some(summary.folder);
                self.notice_message = Some(if skipped.is_empty() {
                    "Hidden parts painted: filled/layers.psd is ready".into()
                } else {
                    format!("Painted, but skipped: {}", skipped.join(", "))
                });
            }
            _ => self.error_message = Some("The engine answered a request with the wrong kind of result".into()),
        }
    }

    pub fn open_picture_or_project(&mut self, path: &Path) {
        if self.awaiting_unsaved_decision() {
            self.pending_open = Some(path.to_path_buf());
            return;
        }
        self.open_path_now(path);
    }

    fn awaiting_unsaved_decision(&self) -> bool {
        self.doc.as_ref().is_some_and(Doc::needs_save)
    }

    fn open_path_now(&mut self, path: &Path) {
        self.error_message = None;
        if path.is_dir() {
            return self.load_project(path);
        }
        if path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("settei")) {
            return self.load_project(path);
        }
        let project = path.with_extension("settei");
        if project.exists() {
            return self.load_project(&project);
        }
        self.open_picture(path);
    }

    fn open_picture(&mut self, path: &Path) {
        match Doc::open_picture(path) {
            Ok(doc) => {
                let image = doc.engine_image_path();
                self.install_document(doc);
                self.send_engine_request(EngineRequest::Open { image }, PendingJob::OpenProject);
            }
            Err(error) => self.error_message = Some(format!("Could not open {}: {error}", path.display())),
        }
    }

    pub fn run_split(&mut self) {
        let Some(doc) = &self.doc else { return };
        if !self.split_model_ready() {
            self.notice_message = Some("Choose the layer split model folder first".into());
            return;
        }
        let Some(project) = doc.dir.clone() else {
            self.notice_message = Some("Save the project first".into());
            return;
        };
        let image = project.join("source.png");
        let archive_file = doc.project_file.clone();
        self.split_panel_open = false;
        self.error_message = None;
        self.working_message = Some("Starting the split".into());
        self.send_engine_request(
            EngineRequest::Split { image, project: project.clone() },
            PendingJob::SplitProject { project_dir: project, archive_file },
        );
    }

    pub fn open_project(&mut self, dir: &Path) {
        if self.awaiting_unsaved_decision() {
            self.pending_open = Some(dir.to_path_buf());
            return;
        }
        self.load_project(dir);
    }

    fn load_project(&mut self, path: &Path) {
        match Doc::open(path) {
            Ok(doc) => {
                let image = doc.engine_image_path();
                self.install_document(doc);
                self.remember_recent_project(path);
                self.send_engine_request(EngineRequest::Open { image }, PendingJob::OpenProject);
            }
            Err(error) => self.error_message = Some(format!("Could not open {}: {error}", path.display())),
        }
    }

    fn finish_split(&mut self, project_dir: &Path, archive_file: Option<PathBuf>) {
        let previous_image_path = self.doc.as_ref().map(|doc| doc.image_path.clone());
        match Doc::open(project_dir) {
            Ok(mut doc) => {
                if let Some(image_path) = previous_image_path {
                    doc.image_path = image_path;
                }
                doc.project_file = archive_file.clone();
                if archive_file.is_some() {
                    doc.has_unsaved_changes = true;
                    if let Err(error) = doc.save() {
                        self.error_message = Some(format!("Could not save: {error}"));
                    }
                }
                let image = doc.engine_image_path();
                self.install_document(doc);
                let recent = archive_file.unwrap_or_else(|| project_dir.to_path_buf());
                self.remember_recent_project(&recent);
                self.send_engine_request(EngineRequest::Open { image }, PendingJob::OpenProject);
            }
            Err(error) => self.error_message = Some(format!("Could not open {}: {error}", project_dir.display())),
        }
    }

    fn install_document(&mut self, doc: Doc) {
        self.active_layer = doc.layers.last().map(|layer| layer.id);
        self.render_buffer = vec![0; (doc.width * doc.height * 4) as usize];
        self.doc = Some(doc);
        self.selection_pieces.clear();
        self.selection_mask = None;
        self.export_summary = None;
        self.filled_folder = None;
        self.fill_layer_names.clear();
        self.selection_model_ready = false;
        self.split_panel_open = false;
        self.fit_pending = true;
        self.redraw_all();
    }

    pub fn needs_save_path(&self) -> bool {
        self.doc.as_ref().is_some_and(|doc| doc.dir.is_none())
    }

    pub fn save_document(&mut self) {
        if self.write_document_now() {
            self.notice_message = Some("Saved".into());
        }
    }

    pub fn save_document_to(&mut self, project_path: &Path, after_save: AfterSave) {
        let result = self.doc.as_mut().map(|doc| doc.save_archive_to(project_path));
        match result {
            Some(Ok(())) => {
                self.remember_recent_project(project_path);
                match after_save {
                    AfterSave::Save => self.notice_message = Some(format!("Saved to {}", project_path.display())),
                    AfterSave::OpenPending => self.discard_and_open_pending(),
                    AfterSave::Split => self.run_split(),
                    AfterSave::Export => self.export_project(),
                    AfterSave::FillHiddenParts => self.fill_hidden_parts(),
                }
            }
            Some(Err(error)) => self.error_message = Some(format!("Could not save: {error}")),
            None => {}
        }
    }

    pub fn run_after_save(&mut self, after_save: AfterSave) {
        match after_save {
            AfterSave::Save => self.save_document(),
            AfterSave::OpenPending => self.save_and_open_pending(),
            AfterSave::Split => self.run_split(),
            AfterSave::Export => self.export_project(),
            AfterSave::FillHiddenParts => self.fill_hidden_parts(),
        }
    }

    pub fn save_and_open_pending(&mut self) {
        if self.write_document_now() {
            self.discard_and_open_pending();
        }
    }

    pub fn discard_and_open_pending(&mut self) {
        if let Some(path) = self.pending_open.take() {
            self.open_path_now(&path);
        }
    }

    fn write_document_now(&mut self) -> bool {
        let Some(doc) = self.doc.as_mut() else { return false };
        match doc.save() {
            Ok(()) => true,
            Err(error) => {
                self.error_message = Some(format!("Could not save: {error}"));
                false
            }
        }
    }

    fn publish_result_folder(&mut self, folder: &Path) -> PathBuf {
        let Some(archive) = self.doc.as_ref().and_then(|doc| doc.project_file.clone()) else {
            return folder.to_path_buf();
        };
        let Some(kind) = folder.file_name() else { return folder.to_path_buf() };
        let mut published_name = archive.file_stem().map_or_else(|| "project".into(), std::ffi::OsStr::to_os_string);
        published_name.push(".");
        published_name.push(kind);
        let destination = archive.with_file_name(published_name);
        match replace_folder(folder, &destination) {
            Ok(()) => destination,
            Err(error) => {
                let kind_name = kind.to_string_lossy();
                self.error_message = Some(format!("Could not copy {kind_name} next to the project: {error}"));
                folder.to_path_buf()
            }
        }
    }

    pub fn redraw_all(&mut self) {
        if let Some(doc) = &self.doc {
            self.redraw_region(PixelRect::full(doc.width, doc.height));
        }
    }

    fn redraw_region(&mut self, region: PixelRect) {
        let Some(doc) = &self.doc else { return };
        let look = RenderLook {
            view: self.view,
            active_layer: self.active_layer,
            selection_mask: self.selection_mask.as_deref(),
        };
        render::render_region(doc, &look, &mut self.render_buffer, region);
        self.display_image.update_rects(doc.width, doc.height, &self.render_buffer, &[region.as_array()]);
    }

    pub fn set_view(&mut self, view: View) {
        self.view = view;
        self.redraw_all();
    }

    pub fn set_active_layer(&mut self, id: LayerId) {
        self.active_layer = Some(id);
        if self.view == View::ActiveLayer {
            self.redraw_all();
        }
    }

    pub fn decrease_brush_size(&mut self) {
        self.brush_radius = (self.brush_radius / BRUSH_SIZE_STEP_FACTOR).max(MIN_BRUSH_RADIUS);
    }

    pub fn increase_brush_size(&mut self) {
        self.brush_radius = (self.brush_radius * BRUSH_SIZE_STEP_FACTOR).min(MAX_BRUSH_RADIUS);
    }

    pub fn zoom_in(&mut self) {
        let [width, height] = self.viewport_size;
        self.zoom_around_point(ZOOM_STEP_FACTOR, width / 2.0, height / 2.0);
    }

    pub fn zoom_out(&mut self) {
        let [width, height] = self.viewport_size;
        self.zoom_around_point(1.0 / ZOOM_STEP_FACTOR, width / 2.0, height / 2.0);
    }

    pub fn fit_picture_to_viewport(&mut self) {
        let Some(doc) = &self.doc else { return };
        let [viewport_width, viewport_height] = self.viewport_size;
        let available_width = viewport_width - FIT_MARGIN_POINTS * 2.0;
        let available_height = viewport_height - FIT_MARGIN_POINTS * 2.0;
        self.zoom = (available_width / doc.width as f32)
            .min(available_height / doc.height as f32)
            .clamp(MIN_ZOOM, MAX_ZOOM);
        self.pan = [
            (viewport_width - doc.width as f32 * self.zoom) / 2.0,
            (viewport_height - doc.height as f32 * self.zoom) / 2.0,
        ];
        self.fit_pending = false;
    }

    pub fn zoom_around_point(&mut self, factor: f32, x: f32, y: f32) {
        let new_zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let zoom_ratio = new_zoom / self.zoom;
        self.pan = [
            x - (x - self.pan[0]) * zoom_ratio,
            y - (y - self.pan[1]) * zoom_ratio,
        ];
        self.zoom = new_zoom;
    }

    pub fn viewport_to_image_point(&self, x: f32, y: f32) -> [f32; 2] {
        [(x - self.pan[0]) / self.zoom, (y - self.pan[1]) / self.zoom]
    }

    pub fn select_at_image_point(&mut self, point: [f32; 2], change: SelectionChange) {
        let Some(doc) = &self.doc else { return };
        let (x, y) = (point[0].floor(), point[1].floor());
        if x < 0.0 || y < 0.0 || x >= doc.width as f32 || y >= doc.height as f32 {
            return;
        }
        if !self.selection_model_ready {
            self.notice_message = Some("Select is still loading; try again in a moment".into());
            return;
        }
        if change == SelectionChange::Replace {
            self.selection_pieces.clear();
        }
        let adds_to_selection = change != SelectionChange::Remove;
        let (x, y) = (x as u32, y as u32);
        self.send_engine_request(
            EngineRequest::Select { x, y, pick: 0 },
            PendingJob::SegmentAnything {
                x,
                y,
                adds_to_selection,
                pick_index: 0,
                replace_previous: false,
            },
        );
    }

    pub fn try_next_selection_guess(&mut self) {
        let Some(last) = self.selection_pieces.last() else { return };
        let (x, y, adds_to_selection, pick_index) = (last.x, last.y, last.adds_to_selection, last.pick_index + 1);
        self.send_engine_request(
            EngineRequest::Select { x, y, pick: pick_index },
            PendingJob::SegmentAnything {
                x,
                y,
                adds_to_selection,
                pick_index,
                replace_previous: true,
            },
        );
    }

    fn rebuild_selection_mask(&mut self) {
        let Some(doc) = &self.doc else { return };
        let mut mask = vec![false; (doc.width * doc.height) as usize];
        for piece in &self.selection_pieces {
            for (selected, &piece_selected) in mask.iter_mut().zip(&piece.mask_by_pixel) {
                if piece_selected {
                    *selected = piece.adds_to_selection;
                }
            }
        }
        for (pixel_index, selected) in mask.iter_mut().enumerate() {
            *selected &= doc.is_pixel_visible(pixel_index);
        }
        self.selection_mask = self.selection_pieces.first().map(|_| mask);
        self.redraw_all();
    }

    pub fn clear_selection(&mut self) {
        if self.selection_mask.take().is_some() || !self.selection_pieces.is_empty() {
            self.selection_pieces.clear();
            self.redraw_all();
        }
    }

    pub fn active_layer_is_translucent(&self) -> bool {
        self.doc
            .as_ref()
            .zip(self.active_layer)
            .and_then(|(doc, id)| doc.layer(id))
            .is_some_and(|layer| layer.translucent)
    }

    pub fn set_brush_opacity(&mut self, opacity: u8) {
        self.brush_opacity = opacity.clamp(MIN_BRUSH_OPACITY, 100);
    }

    pub fn set_brush_hardness(&mut self, hardness: u8) {
        self.brush_hardness = hardness.min(100);
    }

    pub fn assign_selection_to_active_layer(&mut self) {
        let Some(active_layer) = self.active_layer else { return };
        if self.active_layer_is_locked() {
            return;
        }
        let Some(selection_mask) = self.selection_mask.take() else { return };
        let brush_opacity = self.brush_opacity;
        if let Some(doc) = &mut self.doc {
            doc.assign_selection_with_opacity(active_layer, &selection_mask, brush_opacity);
        }
        self.selection_pieces.clear();
        self.redraw_all();
    }

    /// True when the active layer is locked; shows a notice explaining why nothing happened.
    fn active_layer_is_locked(&mut self) -> bool {
        let Some(doc) = &self.doc else { return false };
        let Some(layer) = self.active_layer.and_then(|id| doc.layer(id)) else { return false };
        if !layer.locked {
            return false;
        }
        self.notice_message = Some(format!("{} is locked. Unlock it first.", layer.name));
        true
    }

    pub fn selected_pixel_count(&self) -> usize {
        self.selection_mask
            .as_ref()
            .map_or(0, |mask| mask.iter().filter(|&&selected| selected).count())
    }

    pub fn begin_brush_stroke(&mut self, point: [f32; 2], mode: BrushMode) {
        let Some(active_layer) = self.active_layer else { return };
        if self.active_layer_is_locked() {
            return;
        }
        let brush_opacity = self.brush_opacity;
        let brush_hardness = self.brush_hardness;
        let Some(doc) = &mut self.doc else { return };
        doc.record_undo_snapshot();
        let soft = doc.begin_soft_stroke(active_layer, mode, brush_opacity, brush_hardness);
        self.active_stroke = Some(ActiveStroke { last_point: point, mode, soft });
        self.extend_brush_stroke(point);
    }

    pub fn extend_brush_stroke(&mut self, point: [f32; 2]) {
        let (Some(active_layer), Some(doc)) = (self.active_layer, &mut self.doc) else { return };
        let Some(stroke) = &mut self.active_stroke else { return };
        let region = match &mut stroke.soft {
            Some(soft) => doc.soft_brush(soft, self.brush_radius, stroke.last_point, point),
            None => doc.brush(
                Brush {
                    layer: active_layer,
                    mode: stroke.mode,
                    radius: self.brush_radius,
                    opacity: self.brush_opacity,
                    hardness: self.brush_hardness,
                },
                stroke.last_point,
                point,
            ),
        };
        stroke.last_point = point;
        if let Some(region) = region {
            self.redraw_region(region);
        }
    }

    pub fn finish_brush_stroke(&mut self) {
        self.active_stroke = None;
    }

    pub fn undo(&mut self) {
        if self.doc.as_mut().is_some_and(super::doc::Doc::undo) {
            if self
                .active_layer
                .is_some_and(|active_layer| self.doc.as_ref().and_then(|doc| doc.layer(active_layer)).is_none())
            {
                self.active_layer = self.doc.as_ref().and_then(|doc| doc.layers.last().map(|layer| layer.id));
            }
            self.redraw_all();
        }
    }

    pub fn start_naming(&mut self, naming: LayerNaming) {
        let current = match &naming {
            LayerNaming::RenameLayer(id) => self
                .doc
                .as_ref()
                .and_then(|doc| doc.layer(*id))
                .map(|layer| layer.name.clone())
                .unwrap_or_default(),
            LayerNaming::NewLayer => String::new(),
        };
        self.layer_name_edit = TextEdit::new(current);
        self.layer_naming = Some(naming);
    }

    pub fn finish_layer_naming(&mut self) {
        let name = self.layer_name_edit.text.trim().to_string();
        let (Some(naming), Some(doc)) = (self.layer_naming.take(), &mut self.doc) else { return };
        if name.is_empty() {
            return;
        }
        match naming {
            LayerNaming::NewLayer => {
                let id = doc.add_empty_layer(&name, self.active_layer);
                self.active_layer = Some(id);
            }
            LayerNaming::RenameLayer(id) => doc.rename_layer(id, &name),
        }
        self.redraw_all();
    }

    pub fn delete_layer(&mut self, id: LayerId) {
        let Some(doc) = &self.doc else { return };
        let Some(index) = doc.layers.iter().position(|layer| layer.id == id) else { return };
        if doc.layers[index].locked {
            self.notice_message = Some(format!("{} is locked. Unlock it first.", doc.layers[index].name));
            return;
        }
        let Some(doc) = &mut self.doc else { return };
        doc.delete_layer(id);
        self.active_layer = doc
            .layers
            .get(index.saturating_sub(1))
            .or(doc.layers.first())
            .map(|layer| layer.id);
        self.redraw_all();
    }

    pub fn toggle_layer_lock(&mut self, id: LayerId) {
        let Some(doc) = &mut self.doc else { return };
        let Some(locked) = doc.layer(id).map(|layer| layer.locked) else { return };
        doc.set_layer_locked(id, !locked);
    }

    fn layer_is_locked(&mut self, id: LayerId) -> bool {
        let Some(doc) = &self.doc else { return false };
        let Some(layer) = doc.layer(id) else { return false };
        if !layer.locked {
            return false;
        }
        self.notice_message = Some(format!("{} is locked. Unlock it first.", layer.name));
        true
    }

    pub fn set_layer_translucent(&mut self, id: LayerId, translucent: bool) {
        if self.layer_is_locked(id) {
            return;
        }
        if let Some(doc) = &mut self.doc {
            doc.set_layer_translucent(id, translucent);
        }
        self.redraw_all();
    }

    pub fn begin_layer_opacity_drag(&mut self, id: LayerId) {
        if self.layer_is_locked(id) {
            return;
        }
        if let Some(doc) = &mut self.doc {
            doc.record_undo_snapshot();
        }
    }

    pub fn update_layer_opacity_drag(&mut self, id: LayerId, opacity: u8) {
        if self.layer_is_locked(id) {
            return;
        }
        let changed = self
            .doc
            .as_mut()
            .is_some_and(|doc| doc.set_layer_opacity_without_undo(id, opacity));
        if changed {
            self.redraw_all();
        }
    }

    pub fn move_layer_in_stack(&mut self, id: LayerId, direction: LayerStackDirection) {
        if let Some(doc) = &mut self.doc {
            doc.move_layer_in_stack(id, direction);
        }
        self.redraw_all();
    }

    pub fn export_project(&mut self) {
        if self.doc.as_ref().is_some_and(|doc| doc.layers.is_empty()) {
            self.notice_message = Some("Add or split layers before exporting".into());
            return;
        }
        if self.needs_save_path() {
            self.notice_message = Some("Save the project first".into());
            return;
        }
        if !self.write_document_now() {
            return;
        }
        let Some(project_dir) = self.doc.as_ref().and_then(|doc| doc.dir.clone()) else { return };
        self.export_summary = None;
        self.filled_folder = None;
        self.working_message = Some("Exporting".into());
        self.send_engine_request(EngineRequest::Export { project: project_dir }, PendingJob::Export);
    }

    pub fn fill_hidden_parts(&mut self) {
        if self.needs_save_path() {
            self.notice_message = Some("Save the project first".into());
            return;
        }
        if !self.write_document_now() {
            return;
        }
        let Some(project_dir) = self.doc.as_ref().and_then(|doc| doc.dir.clone()) else { return };
        if self.fill_layer_names.is_empty() {
            return;
        }
        let tags: Vec<String> = self.fill_layer_names.iter().cloned().collect();
        self.working_message = Some("Asking Nano Banana".into());
        self.send_engine_request(EngineRequest::Fill { project: project_dir, tags }, PendingJob::FillHiddenParts);
    }

    pub fn use_model_folder(&mut self, kind: ModelKind, folder: PathBuf) {
        self.model_folders.set(kind, folder);
        self.save_model_folders();
    }

    pub fn clear_model_folder(&mut self, kind: ModelKind) {
        self.model_folders.clear(kind);
        self.save_model_folders();
    }

    fn save_model_folders(&mut self) {
        if let Err(error) = self.save_settings() {
            self.error_message = Some(format!("Could not save the model folder: {error}"));
        }
        if self.is_busy() {
            self.engine_restart_pending = true;
        } else {
            self.engine_restart_pending = false;
            self.start_engine();
        }
    }

    /// Moves `dir` to the front of the recent projects, dropping any older copy.
    fn remember_recent_project(&mut self, dir: &Path) {
        let dir = dir.to_path_buf();
        self.recent_projects.retain(|known| known != &dir);
        self.recent_projects.insert(0, dir);
        self.recent_projects.truncate(MAX_RECENT_PROJECTS);
        if let Err(error) = self.save_settings() {
            self.error_message = Some(format!("Could not save the settings: {error}"));
        }
    }

    fn save_settings(&self) -> Result<(), String> {
        if cfg!(test) {
            return Ok(());
        }
        Settings { models: self.model_folders.clone(), recent_projects: self.recent_projects.clone() }.save()
    }

    pub fn models_ready(&self) -> bool {
        matches!(self.engine_state, EngineState::Ready { split_model: Ok(()), segment_anything: Ok(()), .. })
    }

    pub fn split_model_ready(&self) -> bool {
        matches!(self.engine_state, EngineState::Ready { split_model: Ok(()), .. })
    }

    pub fn save_fal_key(&mut self) {
        let key = self.fal_key_edit.text.trim().to_string();
        let store = rune::credentials::Credentials::system();
        let result = if key.is_empty() {
            store.delete(KEYCHAIN_SERVICE_NAME).map(|_| ())
        } else {
            store.write(KEYCHAIN_SERVICE_NAME, "fal", key.as_bytes())
        };
        self.fal_key_edit = TextEdit::default();
        self.settings_open = false;
        match result {
            Ok(()) => self.start_engine(),
            Err(error) => self.error_message = Some(format!("Could not save the key: {error}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary_folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!(
            "settei-state-test-{}-{:?}-{name}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn write_test_picture(path: &Path) {
        let file = std::fs::File::create(path).unwrap();
        let mut encoder = png::Encoder::new(file, 4, 6);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let pixels: Vec<u8> = (0..24).flat_map(|_| [200, 100, 50, 255]).collect();
        encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
    }

    #[test]
    fn exported_results_are_published_next_to_the_archive_file() {
        let folder = temporary_folder("publish");
        let picture = folder.join("art.png");
        write_test_picture(&picture);
        let archive = folder.join("art.settei");
        let mut state = State::default();
        state.open_picture_or_project(&picture);
        state.save_document_to(&archive, AfterSave::Save);
        let workspace = state.doc.as_ref().unwrap().dir.clone().unwrap();
        let export = workspace.join("export");
        std::fs::create_dir_all(export.join("report")).unwrap();
        std::fs::write(export.join("layers.psd"), b"psd").unwrap();
        std::fs::write(export.join("report").join("index.html"), b"report").unwrap();
        let published = state.publish_result_folder(&export);
        assert_eq!(published, folder.join("art.export"));
        assert_eq!(std::fs::read(folder.join("art.export").join("layers.psd")).unwrap(), b"psd");
        assert!(folder.join("art.export").join("report").join("index.html").exists());
        std::fs::write(export.join("layers.psd"), b"new").unwrap();
        let again = state.publish_result_folder(&export);
        assert_eq!(again, published);
        assert_eq!(std::fs::read(folder.join("art.export").join("layers.psd")).unwrap(), b"new");
        state.doc.as_mut().unwrap().project_file = None;
        let inside_folder = state.publish_result_folder(&export);
        assert_eq!(inside_folder, export, "legacy folder projects keep export/ inside the folder");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn download_completion_defers_engine_restart_while_busy_and_honours_cancel_for_queue() {
        let mut state = State::default();
        state.pending_jobs.insert(1, PendingJob::Export);
        let (sender, updates) = channel();
        let cancelled = Arc::new(AtomicBool::new(true));
        state.active_download = Some(ActiveModelDownload {
            current_kind: ModelKind::Selection,
            remaining: vec![ModelKind::Layers],
            destination: PathBuf::from("/models/sam21-tiny"),
            progress: None,
            cancelled,
            updates,
        });
        sender.send(DownloadUpdate::Done(Ok(()))).unwrap();
        assert!(state.process_download_updates());
        assert!(state.pending_jobs.contains_key(&1), "in-flight Export is not dropped when download finishes");
        assert!(state.engine_restart_pending, "engine restart waits until Export finishes");
        assert!(state.active_download.is_none(), "cancelled queue does not launch the next model");
        assert_eq!(state.model_folders.folder(ModelKind::Selection), PathBuf::from("/models/sam21-tiny"));
    }
}
