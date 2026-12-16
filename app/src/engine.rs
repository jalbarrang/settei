use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use peel_core::fill::{FillSummary, NanoBanana, fill_hidden_parts};
use peel_core::picture::load_picture;
use peel_core::project::{ExportSummary, VISIBLE_ALPHA, create_project, export_project};
use peel_core::sam::{PointLabel, Sam};
use peel_core::split::{SplitModels, split_picture};
use peel_core::{sam, split};

const SPLIT_MODEL_FOLDER: &str = "i-see-through";
const SAM_MODEL_FOLDER: &str = "sam21-tiny";
const SINGLE_CLICK_SHARE_OF_FIGURE: usize = 3;
const WHITE: f32 = 255.0;

pub enum EngineRequest {
    Hello,
    Split { image: PathBuf, project: PathBuf },
    Open { project: PathBuf },
    Select { x: u32, y: u32, pick: usize },
    Export { project: PathBuf },
    Fill { project: PathBuf, tags: Vec<String> },
}

pub enum EngineResult {
    Hello { split_model_ready: bool, segment_anything_ready: bool, fal_key_ready: bool },
    Split,
    Opened,
    Selection { mask_by_pixel: Vec<bool> },
    Exported(ExportSummary),
    Filled(FillSummary),
}

pub enum EngineReply {
    Progress { text: String },
    Done { request_id: u64, result: Result<EngineResult, String> },
}

pub struct Engine {
    requests: Sender<(u64, EngineRequest)>,
    next_request_id: u64,
    pub replies: Receiver<EngineReply>,
}

pub fn resolve_models_dir() -> PathBuf {
    std::env::var_os("PEEL_MODELS")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../models"))
}

struct Worker {
    models: PathBuf,
    fal_key: Option<String>,
    split_models: Option<SplitModels>,
    sam: Option<Sam>,
    single_click_limit: Option<usize>,
    replies: Sender<EngineReply>,
    wake: Box<dyn Fn() + Send>,
}

fn text_error(error: impl ToString) -> String {
    error.to_string()
}

impl Worker {
    fn progress(&self, text: impl Into<String>) {
        let _ = self.replies.send(EngineReply::Progress { text: text.into() });
        (self.wake)();
    }

    fn run(&mut self, request: EngineRequest) -> Result<EngineResult, String> {
        match request {
            EngineRequest::Hello => Ok(EngineResult::Hello {
                split_model_ready: split::models_present(&self.models.join(SPLIT_MODEL_FOLDER)),
                segment_anything_ready: sam::models_present(&self.models.join(SAM_MODEL_FOLDER)),
                fal_key_ready: self.fal_key.is_some(),
            }),
            EngineRequest::Split { image, project } => self.split(&image, &project),
            EngineRequest::Open { project } => self.open(&project),
            EngineRequest::Select { x, y, pick } => self.select(x, y, pick),
            EngineRequest::Export { project } => {
                self.progress("Cleaning up the layers");
                export_project(&project).map(EngineResult::Exported).map_err(text_error)
            }
            EngineRequest::Fill { project, tags } => {
                let fal_key = self.fal_key.clone().ok_or("No fal.ai key: add one in Settings")?;
                let progress = |text: String| self.progress(text);
                fill_hidden_parts(&project, &tags, &NanoBanana { fal_key }, &progress)
                    .map(EngineResult::Filled)
                    .map_err(text_error)
            }
        }
    }

    fn split(&mut self, image: &Path, project: &Path) -> Result<EngineResult, String> {
        if self.split_models.is_none() {
            self.progress("Loading i-See-through");
            self.split_models = Some(SplitModels::load(&self.models.join(SPLIT_MODEL_FOLDER)).map_err(text_error)?);
        }
        self.progress("Splitting the picture into layers");
        let picture = load_picture(image).map_err(text_error)?;
        let models = self.split_models.as_mut().ok_or("i-See-through is not loaded")?;
        let split = split_picture(models, &picture).map_err(text_error)?;
        create_project(project, image, &split).map_err(text_error)?;
        Ok(EngineResult::Split)
    }

    fn open(&mut self, project: &Path) -> Result<EngineResult, String> {
        if self.sam.is_none() {
            self.progress("Loading Segment Anything");
            self.sam = Some(Sam::load(&self.models.join(SAM_MODEL_FOLDER)).map_err(text_error)?);
        }
        self.progress("Reading the picture for Segment Anything");
        let source = load_picture(&project.join("source.png")).map_err(text_error)?;
        let on_white: Vec<u8> = source
            .pixels
            .as_chunks::<4>().0.iter()
            .flat_map(|p| {
                let alpha = p[3] as f32 / 255.0;
                [0, 1, 2].map(|c| (p[c] as f32 * alpha + WHITE * (1.0 - alpha)) as u8)
            })
            .collect();
        let sam = self.sam.as_mut().ok_or("Segment Anything is not loaded")?;
        sam.set_image(&on_white, source.size()).map_err(text_error)?;
        let visible = (0..source.pixel_count()).filter(|&i| source.alpha(i) > VISIBLE_ALPHA).count();
        self.single_click_limit = Some(visible / SINGLE_CLICK_SHARE_OF_FIGURE);
        Ok(EngineResult::Opened)
    }

    fn select(&mut self, x: u32, y: u32, pick: usize) -> Result<EngineResult, String> {
        let (Some(sam), Some(limit)) = (self.sam.as_mut(), self.single_click_limit) else {
            return Err("open a project first".into());
        };
        let point = ([x as f32, y as f32], PointLabel::OnObject);
        let guesses = sam.predict(&[point], Some(limit)).map_err(text_error)?;
        let count = guesses.len();
        let guess = guesses.into_iter().nth(pick % count.max(1)).ok_or("Segment Anything gave no guess")?;
        Ok(EngineResult::Selection { mask_by_pixel: guess.mask })
    }
}

fn panic_text(payload: Box<dyn std::any::Any + Send>) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "the engine hit an internal error".into())
}

impl Engine {
    pub fn spawn(fal_key: Option<String>, on_reply: impl Fn() + Send + 'static) -> Engine {
        let (request_sender, requests) = channel::<(u64, EngineRequest)>();
        let (reply_sender, replies) = channel();
        std::thread::spawn(move || {
            let mut worker = Worker {
                models: resolve_models_dir(),
                fal_key,
                split_models: None,
                sam: None,
                single_click_limit: None,
                replies: reply_sender,
                wake: Box::new(on_reply),
            };
            for (request_id, request) in requests {
                let result = catch_unwind(AssertUnwindSafe(|| worker.run(request))).unwrap_or_else(|p| Err(panic_text(p)));
                if worker.replies.send(EngineReply::Done { request_id, result }).is_err() {
                    return;
                }
                (worker.wake)();
            }
        });
        Engine { requests: request_sender, next_request_id: 1, replies }
    }

    pub fn send(&mut self, request: EngineRequest) -> u64 {
        let request_id = self.next_request_id;
        self.next_request_id += 1;
        let _ = self.requests.send((request_id, request));
        request_id
    }
}
