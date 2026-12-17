use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use rune::{Pixels, TextEdit, Waker};
use settei_core::fill::FillOutcome;

use crate::config::{ModelFolders, ModelKind, Settings};
use crate::doc::{Brush, BrushMode, Doc, LayerId, LayerStackDirection, PixelRect};
use crate::engine::{Engine, EngineReply, EngineRequest, EngineResult};
use crate::render::{self, RenderLook, View};

pub const KEYCHAIN_SERVICE_NAME: &str = "dev.settei.fal";
pub const MIN_ZOOM: f32 = 0.1;
pub const MAX_ZOOM: f32 = 16.0;
const ZOOM_STEP_FACTOR: f32 = 1.25;
const BRUSH_SIZE_STEP_FACTOR: f32 = 1.25;
const MIN_BRUSH_RADIUS: f32 = 1.0;
const MAX_BRUSH_RADIUS: f32 = 120.0;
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
    PrepareProject { project_dir: PathBuf },
    SplitProject { project_dir: PathBuf },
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

#[derive(Clone, Copy)]
struct ActiveStroke {
    last_point: [f32; 2],
    mode: BrushMode,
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
    pub fal_key_edit: TextEdit,
    pub has_fal_key: bool,
    pub model_folders: ModelFolders,
    pub recent_projects: Vec<PathBuf>,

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
            fal_key_edit: TextEdit::default(),
            has_fal_key: false,
            model_folders: settings.models,
            recent_projects: settings
                .recent_projects
                .into_iter()
                .filter(|dir| dir.join("settei.json").exists())
                .take(MAX_RECENT_PROJECTS)
                .collect(),
            export_summary: None,
            fill_layer_names: BTreeSet::new(),
            filled_folder: None,
        }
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
        if let Some(project) = self.doc.as_ref().map(|doc| doc.dir.clone()) {
            self.send_engine_request(EngineRequest::Open { project }, PendingJob::OpenProject);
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
                    PendingJob::PrepareProject { .. }
                        | PendingJob::SplitProject { .. }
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
        let changed = !replies.is_empty();
        for reply in replies {
            match reply {
                EngineReply::Progress { text } => self.working_message = Some(text),
                EngineReply::Done { request_id, result } => {
                    let Some(job) = self.pending_jobs.remove(&request_id) else { continue };
                    if !self.is_busy() {
                        self.working_message = None;
                    }
                    match result {
                        Ok(result) => self.finish_job(job, result),
                        Err(error) => self.error_message = Some(error),
                    }
                }
            }
        }
        changed
    }

    fn finish_job(&mut self, job: PendingJob, result: EngineResult) {
        match (job, result) {
            (PendingJob::Hello, EngineResult::Hello { split_model, segment_anything, fal_key_ready }) => {
                self.engine_state = EngineState::Ready { split_model, segment_anything, fal_key_ready };
            }
            (PendingJob::PrepareProject { project_dir }, EngineResult::Prepared) => {
                self.open_project(&project_dir);
                if self.doc.as_ref().is_some_and(|doc| doc.dir == project_dir) {
                    self.split_panel_open = true;
                }
            }
            (PendingJob::SplitProject { project_dir }, EngineResult::Split) => self.load_project(&project_dir),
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
            (PendingJob::Export, EngineResult::Exported(summary)) => {
                self.export_summary = Some(ExportInfo {
                    folder: summary.folder,
                    layer_count: summary.layers as u64,
                    hole_pixel_count: summary.holes_px as u64,
                    off_colour_pixel_count: summary.wrong_px as u64,
                });
                self.notice_message = Some("Exported: layers.psd is ready".into());
            }
            (PendingJob::FillHiddenParts, EngineResult::Filled(summary)) => {
                let skipped: Vec<String> = summary
                    .layers
                    .iter()
                    .filter_map(|outcome| match outcome {
                        FillOutcome::Skipped { tag, skipped } => Some(format!("{tag} ({skipped})")),
                        FillOutcome::Filled { .. } => None,
                    })
                    .collect();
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
        self.error_message = None;
        if path.join("settei.json").exists() {
            return self.open_project(path);
        }
        let project_dir = path.with_extension("settei");
        if project_dir.join("settei.json").exists() {
            return self.open_project(&project_dir);
        }
        if self.engine.is_none() {
            self.error_message = Some("The engine is not running".into());
            return;
        }
        self.working_message = Some("Reading the picture".into());
        let request = EngineRequest::Prepare { image: path.to_path_buf(), project: project_dir.clone() };
        self.send_engine_request(request, PendingJob::PrepareProject { project_dir });
    }

    pub fn run_split(&mut self) {
        let Some(doc) = &self.doc else { return };
        if !self.split_model_ready() {
            self.notice_message = Some("Choose the layer split model folder first".into());
            return;
        }
        let image = doc.dir.join("source.png");
        let project = doc.dir.clone();
        self.split_panel_open = false;
        self.error_message = None;
        self.working_message = Some("Starting the split".into());
        self.send_engine_request(EngineRequest::Split { image, project: project.clone() }, PendingJob::SplitProject { project_dir: project });
    }

    pub fn open_project(&mut self, dir: &Path) {
        self.save_current_document();
        self.load_project(dir);
    }

    fn load_project(&mut self, dir: &Path) {
        match Doc::open(dir) {
            Ok(doc) => {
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
                self.remember_recent_project(dir);
                self.send_engine_request(EngineRequest::Open { project: dir.to_path_buf() }, PendingJob::OpenProject);
            }
            Err(error) => self.error_message = Some(format!("Could not open {}: {error}", dir.display())),
        }
    }

    fn save_current_document(&mut self) {
        if let Some(doc) = &mut self.doc
            && doc.has_unsaved_changes
            && let Err(error) = doc.save()
        {
            self.error_message = Some(format!("Could not save: {error}"));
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

    pub fn assign_selection_to_active_layer(&mut self) {
        let Some(active_layer) = self.active_layer else { return };
        if self.active_layer_is_locked() {
            return;
        }
        let Some(selection_mask) = self.selection_mask.take() else { return };
        if let Some(doc) = &mut self.doc {
            doc.assign_selection_to_layer(active_layer, &selection_mask);
        }
        self.selection_pieces.clear();
        self.save_current_document();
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
        if self.active_layer.is_none() || self.active_layer_is_locked() {
            return;
        }
        let Some(doc) = &mut self.doc else { return };
        doc.record_undo_snapshot();
        self.active_stroke = Some(ActiveStroke { last_point: point, mode });
        self.extend_brush_stroke(point);
    }

    pub fn extend_brush_stroke(&mut self, point: [f32; 2]) {
        let (Some(stroke), Some(active_layer), Some(doc)) = (self.active_stroke, self.active_layer, &mut self.doc) else {
            return;
        };
        if let Some(region) = doc.brush(Brush { layer: active_layer, mode: stroke.mode, radius: self.brush_radius }, stroke.last_point, point) {
            self.redraw_region(region);
        }
        self.active_stroke = Some(ActiveStroke { last_point: point, mode: stroke.mode });
    }

    pub fn finish_brush_stroke(&mut self) {
        if self.active_stroke.take().is_some() {
            self.save_current_document();
        }
    }

    pub fn undo(&mut self) {
        if self.doc.as_mut().is_some_and(super::doc::Doc::undo) {
            if self
                .active_layer
                .is_some_and(|active_layer| self.doc.as_ref().and_then(|doc| doc.layer(active_layer)).is_none())
            {
                self.active_layer = self.doc.as_ref().and_then(|doc| doc.layers.last().map(|layer| layer.id));
            }
            self.save_current_document();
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
        self.save_current_document();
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
        self.save_current_document();
        self.redraw_all();
    }

    pub fn toggle_layer_lock(&mut self, id: LayerId) {
        let Some(doc) = &mut self.doc else { return };
        let Some(locked) = doc.layer(id).map(|layer| layer.locked) else { return };
        doc.set_layer_locked(id, !locked);
        self.save_current_document();
    }

    pub fn move_layer_in_stack(&mut self, id: LayerId, direction: LayerStackDirection) {
        if let Some(doc) = &mut self.doc {
            doc.move_layer_in_stack(id, direction);
        }
        self.save_current_document();
    }

    pub fn export_project(&mut self) {
        self.save_current_document();
        if self.doc.as_ref().is_some_and(|doc| doc.layers.is_empty()) {
            self.notice_message = Some("Add or split layers before exporting".into());
            return;
        }
        let Some(project_dir) = self.doc.as_ref().map(|doc| doc.dir.clone()) else { return };
        self.export_summary = None;
        self.filled_folder = None;
        self.working_message = Some("Exporting".into());
        self.send_engine_request(EngineRequest::Export { project: project_dir }, PendingJob::Export);
    }

    pub fn fill_hidden_parts(&mut self) {
        let Some(project_dir) = self.doc.as_ref().map(|doc| doc.dir.clone()) else { return };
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
        self.start_engine();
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
