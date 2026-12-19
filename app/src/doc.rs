use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::hash::{Hash, Hasher};
use std::io::{self, BufWriter};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub const VISIBLE_ALPHA_THRESHOLD: u8 = 128;
const UNDO_HISTORY_LIMIT: usize = 40;
const LAYER_PALETTE: [&str; 20] = [
    "#e6194b", "#3cb44b", "#ffe119", "#4363d8", "#f58231", "#911eb4", "#46f0f0", "#f032e6", "#bcf60c",
    "#fabebe", "#008080", "#e6beff", "#9a6324", "#fffac8", "#800000", "#aaffc3", "#808000", "#ffd8b1",
    "#000075", "#808080",
];

pub type LayerId = u16;
pub const NO_LAYER: i16 = -1;

fn default_layer_opacity() -> u8 {
    100
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Layer {
    pub id: LayerId,
    pub name: String,
    #[serde(rename = "colour")]
    pub colour_hex: String,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub translucent: bool,
    #[serde(default = "default_layer_opacity")]
    pub opacity: u8,
}

impl Layer {
    pub fn rgb(&self) -> [u8; 3] {
        let component = |start: usize| {
            u8::from_str_radix(self.colour_hex.get(start..start + 2).unwrap_or("80"), 16).unwrap_or(128)
        };
        [component(1), component(3), component(5)]
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ProjectMeta {
    version: u32,
    #[serde(rename = "image")]
    image_path: String,
    width: u32,
    height: u32,
    #[serde(rename = "next_id")]
    next_layer_id: LayerId,
    layers: Vec<Layer>,
}

#[derive(Clone)]
struct UndoSnapshot {
    owner_by_pixel: Vec<i16>,
    layers: Vec<Layer>,
    translucent_masks: HashMap<LayerId, Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRect {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
}

impl PixelRect {
    pub fn full(width: u32, height: u32) -> Self {
        Self { x0: 0, y0: 0, x1: width, y1: height }
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }

    pub fn as_array(self) -> [u32; 4] {
        [self.x0, self.y0, self.x1, self.y1]
    }
}

#[derive(Clone, Copy)]
pub struct Brush {
    pub layer: LayerId,
    pub mode: BrushMode,
    pub radius: f32,
    pub opacity: u8,
    pub hardness: u8,
}

#[derive(Clone)]
pub struct SoftStroke {
    pub layer: LayerId,
    pub mode: BrushMode,
    pub opacity: u8,
    pub hardness: u8,
    base_mask: Vec<u8>,
    coverage: Vec<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrushMode {
    Paint,
    Erase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerStackDirection {
    TowardFront,
    TowardBack,
}

pub struct Doc {
    pub dir: Option<PathBuf>,
    pub project_file: Option<PathBuf>,
    pub image_path: String,
    pub width: u32,
    pub height: u32,
    pub source_rgba: Vec<u8>,
    pub owner_by_pixel: Vec<i16>,
    pub layers: Vec<Layer>,
    pub translucent_masks: HashMap<LayerId, Vec<u8>>,
    pub has_split: bool,
    next_layer_id: LayerId,
    undo_history: Vec<UndoSnapshot>,
    pub has_unsaved_changes: bool,
}

impl Doc {
    pub fn open(path: &Path) -> io::Result<Doc> {
        if path.is_dir() { Self::open_folder(path) } else { Self::open_archive(path) }
    }

    pub fn is_project(path: &Path) -> bool {
        if path.is_dir() {
            path.join("settei.json").exists()
        } else {
            path.is_file() && path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("settei"))
        }
    }

    fn open_folder(dir: &Path) -> io::Result<Doc> {
        let meta: ProjectMeta = serde_json::from_slice(&std::fs::read(dir.join("settei.json"))?).map_err(io::Error::other)?;
        let (width, height, source_rgba) = read_png_as(&dir.join("source.png"), png::ColorType::Rgba)?;
        let (owner_width, owner_height, owner_bytes) = read_png_as(&dir.join("owner.png"), png::ColorType::Grayscale)?;
        if (width, height) != (meta.width, meta.height) || (owner_width, owner_height) != (width, height) {
            return Err(io::Error::other("source.png, owner.png and settei.json disagree on the size"));
        }
        let owner_by_pixel = owner_bytes.iter().map(|&value| i16::from(value) - 1).collect();
        let pixel_count = (width * height) as usize;
        let mut translucent_masks = HashMap::new();
        for layer in &meta.layers {
            if !layer.translucent {
                continue;
            }
            let mask_path = dir.join("masks").join(format!("{}.png", layer.id));
            let mask = if mask_path.exists() {
                let (mask_width, mask_height, mask_bytes) = read_png_as(&mask_path, png::ColorType::Grayscale)?;
                if (mask_width, mask_height) != (width, height) {
                    return Err(io::Error::other(format!("masks/{}.png disagrees on the size", layer.id)));
                }
                mask_bytes
            } else {
                vec![0u8; pixel_count]
            };
            translucent_masks.insert(layer.id, mask);
        }
        Ok(Doc {
            dir: Some(dir.to_owned()),
            project_file: None,
            image_path: meta.image_path,
            width,
            height,
            source_rgba,
            owner_by_pixel,
            layers: meta.layers,
            translucent_masks,
            has_split: dir.join("split").join("layers.json").exists(),
            next_layer_id: meta.next_layer_id,
            undo_history: Vec::new(),
            has_unsaved_changes: false,
        })
    }

    fn open_archive(archive_path: &Path) -> io::Result<Doc> {
        let workspace = fresh_archive_workspace(archive_path)?;
        extract_project_archive(archive_path, &workspace)?;
        let mut doc = Self::open_folder(&workspace)?;
        doc.project_file = Some(archive_path.to_path_buf());
        Ok(doc)
    }

    pub fn open_picture(path: &Path) -> Result<Doc, String> {
        let picture = settei_core::picture::load_picture(path).map_err(|error| error.to_string())?;
        let width = u32::try_from(picture.width).map_err(|error| error.to_string())?;
        let height = u32::try_from(picture.height).map_err(|error| error.to_string())?;
        let pixel_count = picture.pixel_count();
        Ok(Doc {
            dir: None,
            project_file: None,
            image_path: path.to_string_lossy().into_owned(),
            width,
            height,
            source_rgba: picture.pixels,
            owner_by_pixel: vec![NO_LAYER; pixel_count],
            layers: Vec::new(),
            translucent_masks: HashMap::new(),
            has_split: false,
            next_layer_id: 0,
            undo_history: Vec::new(),
            has_unsaved_changes: true,
        })
    }

    pub fn needs_save(&self) -> bool {
        self.dir.is_none() || self.has_unsaved_changes
    }

    pub fn engine_image_path(&self) -> PathBuf {
        match &self.dir {
            Some(dir) => dir.join("source.png"),
            None => PathBuf::from(&self.image_path),
        }
    }

    pub fn suggested_project_name(&self) -> String {
        if let Some(file) = &self.project_file
            && let Some(name) = file.file_name()
        {
            return name.to_string_lossy().into_owned();
        }
        if let Some(dir) = &self.dir
            && let Some(name) = dir.file_name()
        {
            return name.to_string_lossy().into_owned();
        }
        let stem = Path::new(&self.image_path)
            .file_stem()
            .map_or_else(|| "project".into(), |stem| stem.to_string_lossy().into_owned());
        format!("{stem}.settei")
    }

    pub fn suggested_project_folder(&self) -> Option<PathBuf> {
        if let Some(file) = &self.project_file {
            return file.parent().map(Path::to_path_buf);
        }
        if let Some(dir) = &self.dir {
            return dir.parent().map(Path::to_path_buf);
        }
        Path::new(&self.image_path)
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(Path::to_path_buf)
    }

    pub fn save(&mut self) -> io::Result<()> {
        if let Some(archive_path) = self.project_file.clone() {
            let workspace = self.dir.clone().ok_or_else(|| io::Error::other("the project has no working folder"))?;
            self.write_project_files(&workspace)?;
            write_project_archive(&workspace, &archive_path)?;
            self.has_split = workspace.join("split").join("layers.json").exists();
            self.has_unsaved_changes = false;
            return Ok(());
        }
        let dir = self.dir.clone().ok_or_else(|| io::Error::other("choose a location for the project first"))?;
        self.write_project_files(&dir)?;
        self.has_split = dir.join("split").join("layers.json").exists();
        self.has_unsaved_changes = false;
        Ok(())
    }

    pub fn save_archive_to(&mut self, archive_path: &Path) -> io::Result<()> {
        let workspace = match (self.project_file.is_some(), self.dir.clone()) {
            (true, Some(existing)) => existing,
            _ => {
                let workspace = fresh_archive_workspace(archive_path)?;
                if let Some(previous_dir) = self.dir.clone() {
                    let previous_split = previous_dir.join("split");
                    if previous_split.join("layers.json").exists() {
                        copy_dir_contents(&previous_split, &workspace.join("split"))?;
                    }
                }
                workspace
            }
        };
        self.write_project_files(&workspace)?;
        write_project_archive(&workspace, archive_path)?;
        self.has_split = workspace.join("split").join("layers.json").exists();
        self.dir = Some(workspace);
        self.project_file = Some(archive_path.to_path_buf());
        self.has_unsaved_changes = false;
        Ok(())
    }

    fn write_project_files(&mut self, dir: &Path) -> io::Result<()> {
        std::fs::create_dir_all(dir)?;
        if !dir.join("source.png").exists() {
            replace_file_atomically(&dir.join("source.png"), &dir.join(".source.png.tmp"), |temporary| {
                write_png(temporary, self.width, self.height, png::ColorType::Rgba, &self.source_rgba)
            })?;
        }
        let meta = ProjectMeta {
            version: 1,
            image_path: self.image_path.clone(),
            width: self.width,
            height: self.height,
            next_layer_id: self.next_layer_id,
            layers: self.layers.clone(),
        };
        let json = serde_json::to_vec_pretty(&meta).map_err(io::Error::other)?;
        let owner_bytes: Vec<u8> = self.owner_by_pixel.iter().map(|&owner| (owner + 1) as u8).collect();
        replace_file_atomically(&dir.join("owner.png"), &dir.join(".owner.png.tmp"), |temporary| {
            write_png(temporary, self.width, self.height, png::ColorType::Grayscale, &owner_bytes)
        })?;
        replace_file_atomically(&dir.join("settei.json"), &dir.join(".settei.json.tmp"), |temporary| {
            std::fs::write(temporary, json)
        })?;
        self.write_translucent_masks(dir)?;
        Ok(())
    }

    fn write_translucent_masks(&self, dir: &Path) -> io::Result<()> {
        let masks_dir = dir.join("masks");
        let translucent_ids: HashSet<LayerId> = self
            .layers
            .iter()
            .filter(|layer| layer.translucent)
            .map(|layer| layer.id)
            .collect();
        if translucent_ids.is_empty() {
            if masks_dir.exists() {
                std::fs::remove_dir_all(&masks_dir)?;
            }
            return Ok(());
        }
        std::fs::create_dir_all(&masks_dir)?;
        let pixel_count = (self.width * self.height) as usize;
        let expected_names: HashSet<String> = translucent_ids.iter().map(|id| format!("{id}.png")).collect();
        for entry in std::fs::read_dir(&masks_dir)? {
            let entry = entry?;
            let file_name = entry.file_name().to_string_lossy().into_owned();
            if !expected_names.contains(&file_name) && entry.file_type()?.is_file() {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        for id in translucent_ids {
            let fallback;
            let mask = match self.translucent_masks.get(&id) {
                Some(mask) => mask.as_slice(),
                None => {
                    fallback = vec![0u8; pixel_count];
                    fallback.as_slice()
                }
            };
            let final_path = masks_dir.join(format!("{id}.png"));
            let temporary_path = masks_dir.join(format!(".{id}.png.tmp"));
            replace_file_atomically(&final_path, &temporary_path, |temporary| {
                write_png(temporary, self.width, self.height, png::ColorType::Grayscale, mask)
            })?;
        }
        Ok(())
    }

    pub fn is_pixel_visible(&self, pixel_index: usize) -> bool {
        self.source_rgba[pixel_index * 4 + 3] > VISIBLE_ALPHA_THRESHOLD
    }

    pub fn layer(&self, id: LayerId) -> Option<&Layer> {
        self.layers.iter().find(|layer| layer.id == id)
    }

    pub fn translucent_mask(&self, id: LayerId) -> Option<&[u8]> {
        self.translucent_masks.get(&id).map(Vec::as_slice)
    }

    pub fn layer_pixel_counts(&self) -> Vec<u32> {
        let mut counts = vec![0u32; self.next_layer_id as usize + 1];
        for &owner in &self.owner_by_pixel {
            if owner >= 0 {
                counts[owner as usize] += 1;
            }
        }
        for layer in &self.layers {
            if layer.translucent
                && let Some(mask) = self.translucent_masks.get(&layer.id)
            {
                counts[layer.id as usize] = mask.iter().filter(|&&alpha| alpha > 0).count() as u32;
            }
        }
        counts
    }

    pub fn unowned_visible_pixel_count(&self) -> usize {
        self.owner_by_pixel
            .iter()
            .enumerate()
            .filter(|&(pixel_index, &owner)| owner == NO_LAYER && self.is_pixel_visible(pixel_index))
            .count()
    }

    pub fn opaque_layer_at_pixel(&self, x: i32, y: i32) -> Option<LayerId> {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return None;
        }
        let owner = self.owner_by_pixel[(y as u32 * self.width + x as u32) as usize];
        (owner >= 0).then_some(owner as LayerId)
    }

    pub fn translucent_layer_at_pixel(&self, x: i32, y: i32) -> Option<LayerId> {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return None;
        }
        let pixel_index = (y as u32 * self.width + x as u32) as usize;
        for layer in self.layers.iter().rev() {
            if layer.translucent
                && layer.opacity > 0
                && self.translucent_masks.get(&layer.id).is_some_and(|mask| mask[pixel_index] > 0)
            {
                return Some(layer.id);
            }
        }
        None
    }

    pub fn layer_at_pixel(&self, x: i32, y: i32) -> Option<LayerId> {
        self.translucent_layer_at_pixel(x, y).or_else(|| self.opaque_layer_at_pixel(x, y))
    }

    pub fn record_undo_snapshot(&mut self) {
        self.undo_history.push(UndoSnapshot {
            owner_by_pixel: self.owner_by_pixel.clone(),
            layers: self.layers.clone(),
            translucent_masks: self.translucent_masks.clone(),
        });
        if self.undo_history.len() > UNDO_HISTORY_LIMIT {
            self.undo_history.remove(0);
        }
        self.has_unsaved_changes = true;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_history.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        let Some(snapshot) = self.undo_history.pop() else { return false };
        self.owner_by_pixel = snapshot.owner_by_pixel;
        self.layers = snapshot.layers;
        self.translucent_masks = snapshot.translucent_masks;
        self.has_unsaved_changes = true;
        true
    }

    pub fn begin_soft_stroke(
        &mut self,
        layer: LayerId,
        mode: BrushMode,
        opacity: u8,
        hardness: u8,
    ) -> Option<SoftStroke> {
        if !self.layer(layer).is_some_and(|entry| entry.translucent) {
            return None;
        }
        let pixel_count = (self.width * self.height) as usize;
        let base_mask = self
            .translucent_masks
            .entry(layer)
            .or_insert_with(|| vec![0u8; pixel_count])
            .clone();
        Some(SoftStroke {
            layer,
            mode,
            opacity: opacity.clamp(1, 100),
            hardness: hardness.min(100),
            base_mask,
            coverage: vec![0.0; pixel_count],
        })
    }

    pub fn soft_brush(
        &mut self,
        stroke: &mut SoftStroke,
        radius: f32,
        from: [f32; 2],
        to: [f32; 2],
    ) -> Option<PixelRect> {
        let stamp_radius = radius.max(0.5);
        let length = ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2)).sqrt();
        let step_size = (stamp_radius * 0.25).max(0.5);
        let step_count = (length / step_size).ceil().max(1.0) as usize;
        let mut changed_bounds: Option<PixelRect> = None;
        for step in 0..=step_count {
            let progress = step as f32 / step_count as f32;
            let centre_x = from[0] + (to[0] - from[0]) * progress;
            let centre_y = from[1] + (to[1] - from[1]) * progress;
            if let Some(bounds) = self.soft_stamp(stroke, stamp_radius, [centre_x, centre_y]) {
                changed_bounds = Some(match changed_bounds {
                    Some(existing) => existing.union(bounds),
                    None => bounds,
                });
            }
        }
        changed_bounds
    }

    fn soft_stamp(&mut self, stroke: &mut SoftStroke, radius: f32, [centre_x, centre_y]: [f32; 2]) -> Option<PixelRect> {
        let min_x = (centre_x - radius).floor().max(0.0) as u32;
        let min_y = (centre_y - radius).floor().max(0.0) as u32;
        let max_x = ((centre_x + radius).ceil() + 1.0).min(self.width as f32).max(0.0) as u32;
        let max_y = ((centre_y + radius).ceil() + 1.0).min(self.height as f32).max(0.0) as u32;
        if min_x >= max_x || min_y >= max_y {
            return None;
        }
        let pixel_count = (self.width * self.height) as usize;
        let hardness = f32::from(stroke.hardness) / 100.0;
        let opacity = f32::from(stroke.opacity) / 100.0;
        let source_rgba = &self.source_rgba;
        let width = self.width;
        let mask = self
            .translucent_masks
            .entry(stroke.layer)
            .or_insert_with(|| vec![0u8; pixel_count]);
        for y in min_y..max_y {
            for x in min_x..max_x {
                let offset_x = x as f32 + 0.5 - centre_x;
                let offset_y = y as f32 + 0.5 - centre_y;
                let normalized = (offset_x * offset_x + offset_y * offset_y).sqrt() / radius;
                if normalized >= 1.0 {
                    continue;
                }
                let pixel_index = (y * width + x) as usize;
                if source_rgba[pixel_index * 4 + 3] == 0 {
                    continue;
                }
                let falloff = if hardness >= 0.99 {
                    1.0
                } else {
                    let edge = ((normalized - hardness) / (1.0 - hardness)).clamp(0.0, 1.0);
                    1.0 - edge * edge * (3.0 - 2.0 * edge)
                };
                if falloff <= stroke.coverage[pixel_index] {
                    continue;
                }
                stroke.coverage[pixel_index] = falloff;
                let strength = falloff * opacity;
                let base = f32::from(stroke.base_mask[pixel_index]) / 255.0;
                let updated = match stroke.mode {
                    BrushMode::Paint => base + (1.0 - base) * strength,
                    BrushMode::Erase => base * (1.0 - strength),
                };
                mask[pixel_index] = (updated * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
        Some(PixelRect { x0: min_x, y0: min_y, x1: max_x, y1: max_y })
    }

    pub fn brush(&mut self, brush: Brush, from: [f32; 2], to: [f32; 2]) -> Option<PixelRect> {
        if let Some(mut stroke) = self.begin_soft_stroke(brush.layer, brush.mode, brush.opacity, brush.hardness) {
            return self.soft_brush(&mut stroke, brush.radius, from, to);
        }
        let stamp = Brush { radius: brush.radius.max(0.5), ..brush };
        let stamp_radius = stamp.radius;
        let length = ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2)).sqrt();
        let step_count = (length / (stamp_radius * 0.5)).ceil().max(1.0) as usize;
        let mut changed_bounds: Option<PixelRect> = None;
        for step in 0..=step_count {
            let progress = step as f32 / step_count as f32;
            let centre_x = from[0] + (to[0] - from[0]) * progress;
            let centre_y = from[1] + (to[1] - from[1]) * progress;
            if let Some(bounds) = self.stamp(stamp, [centre_x, centre_y]) {
                changed_bounds = Some(match changed_bounds {
                    Some(existing) => existing.union(bounds),
                    None => bounds,
                });
            }
        }
        changed_bounds
    }

    fn stamp(&mut self, Brush { layer, mode, radius, .. }: Brush, [centre_x, centre_y]: [f32; 2]) -> Option<PixelRect> {
        let min_x = (centre_x - radius).floor().max(0.0) as u32;
        let min_y = (centre_y - radius).floor().max(0.0) as u32;
        let max_x = ((centre_x + radius).ceil() + 1.0).min(self.width as f32).max(0.0) as u32;
        let max_y = ((centre_y + radius).ceil() + 1.0).min(self.height as f32).max(0.0) as u32;
        if min_x >= max_x || min_y >= max_y {
            return None;
        }
        let layer_id = layer as i16;
        for y in min_y..max_y {
            for x in min_x..max_x {
                let offset_x = x as f32 + 0.5 - centre_x;
                let offset_y = y as f32 + 0.5 - centre_y;
                if offset_x * offset_x + offset_y * offset_y > radius * radius {
                    continue;
                }
                let pixel_index = (y * self.width + x) as usize;
                match mode {
                    BrushMode::Paint if self.is_pixel_visible(pixel_index) => {
                        self.owner_by_pixel[pixel_index] = layer_id;
                    }
                    BrushMode::Erase if self.owner_by_pixel[pixel_index] == layer_id => {
                        self.owner_by_pixel[pixel_index] = NO_LAYER;
                    }
                    _ => {}
                }
            }
        }
        Some(PixelRect { x0: min_x, y0: min_y, x1: max_x, y1: max_y })
    }

    pub fn assign_selection_with_opacity(&mut self, layer: LayerId, selection_mask: &[bool], opacity: u8) {
        self.record_undo_snapshot();
        if self.layer(layer).is_some_and(|entry| entry.translucent) {
            let pixel_count = (self.width * self.height) as usize;
            let strength = f32::from(opacity.clamp(1, 100)) / 100.0;
            let source_rgba = &self.source_rgba;
            let mask = self
                .translucent_masks
                .entry(layer)
                .or_insert_with(|| vec![0u8; pixel_count]);
            for (pixel_index, &selected) in selection_mask.iter().enumerate() {
                if selected && source_rgba[pixel_index * 4 + 3] > 0 {
                    let base = f32::from(mask[pixel_index]) / 255.0;
                    let updated = base + (1.0 - base) * strength;
                    mask[pixel_index] = (updated * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
            return;
        }
        for (pixel_index, &selected) in selection_mask.iter().enumerate() {
            if selected && self.is_pixel_visible(pixel_index) {
                self.owner_by_pixel[pixel_index] = layer as i16;
            }
        }
    }

    pub fn add_empty_layer(&mut self, name: &str, above: Option<LayerId>) -> LayerId {
        self.record_undo_snapshot();
        let id = self.next_layer_id;
        self.next_layer_id += 1;
        let insert_at = above
            .and_then(|layer_id| self.layer_index(layer_id))
            .map_or(self.layers.len(), |index| index + 1);
        let colour_hex = LAYER_PALETTE[id as usize % LAYER_PALETTE.len()].to_string();
        self.layers.insert(
            insert_at,
            Layer {
                id,
                name: name.to_string(),
                colour_hex,
                locked: false,
                translucent: false,
                opacity: default_layer_opacity(),
            },
        );
        id
    }

    pub fn set_layer_locked(&mut self, id: LayerId, locked: bool) {
        let Some(index) = self.layer_index(id) else { return };
        if self.layers[index].locked == locked {
            return;
        }
        self.record_undo_snapshot();
        self.layers[index].locked = locked;
    }

    pub fn set_layer_translucent(&mut self, id: LayerId, translucent: bool) {
        let Some(index) = self.layer_index(id) else { return };
        if self.layers[index].translucent == translucent {
            return;
        }
        self.record_undo_snapshot();
        let pixel_count = (self.width * self.height) as usize;
        if translucent {
            let mut mask = vec![0u8; pixel_count];
            let target_id = id as i16;
            for (pixel_index, owner) in self.owner_by_pixel.iter_mut().enumerate() {
                if *owner == target_id {
                    mask[pixel_index] = 255;
                    *owner = NO_LAYER;
                }
            }
            self.translucent_masks.insert(id, mask);
            self.layers[index].translucent = true;
        } else {
            if let Some(mask) = self.translucent_masks.remove(&id) {
                for (pixel_index, &alpha) in mask.iter().enumerate() {
                    if alpha > VISIBLE_ALPHA_THRESHOLD && self.is_pixel_visible(pixel_index) {
                        self.owner_by_pixel[pixel_index] = id as i16;
                    }
                }
            }
            self.layers[index].translucent = false;
            self.layers[index].opacity = default_layer_opacity();
        }
    }

    pub fn set_layer_opacity_without_undo(&mut self, id: LayerId, opacity: u8) -> bool {
        let clamped = opacity.min(100);
        let Some(index) = self.layer_index(id) else { return false };
        if self.layers[index].opacity == clamped {
            return false;
        }
        self.layers[index].opacity = clamped;
        self.has_unsaved_changes = true;
        true
    }

    pub fn rename_layer(&mut self, id: LayerId, name: &str) {
        let Some(index) = self.layer_index(id) else { return };
        if self.layers[index].name == name {
            return;
        }
        self.record_undo_snapshot();
        self.layers[index].name = name.to_string();
    }

    pub fn delete_layer(&mut self, id: LayerId) {
        let Some(index) = self.layer_index(id) else { return };
        self.record_undo_snapshot();
        self.layers.remove(index);
        self.translucent_masks.remove(&id);
        let deleted_id = id as i16;
        for owner in &mut self.owner_by_pixel {
            if *owner == deleted_id {
                *owner = NO_LAYER;
            }
        }
    }

    pub fn move_layer_in_stack(&mut self, id: LayerId, direction: LayerStackDirection) {
        let Some(current_index) = self.layer_index(id) else { return };
        let target_index = match direction {
            LayerStackDirection::TowardFront => current_index + 1,
            LayerStackDirection::TowardBack => match current_index.checked_sub(1) {
                Some(index) => index,
                None => return,
            },
        };
        if target_index >= self.layers.len() {
            return;
        }
        self.record_undo_snapshot();
        self.layers.swap(current_index, target_index);
    }

    fn layer_index(&self, id: LayerId) -> Option<usize> {
        self.layers.iter().position(|layer| layer.id == id)
    }
}

fn archive_workspace_path(archive_path: &Path) -> PathBuf {
    let identity = std::fs::canonicalize(archive_path).unwrap_or_else(|_| archive_path.to_path_buf());
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    identity.to_string_lossy().hash(&mut hasher);
    let raw_stem = archive_path.file_stem().map_or_else(|| "project".into(), |stem| stem.to_string_lossy().into_owned());
    let stem: String = raw_stem.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    std::env::temp_dir().join("settei-workspaces").join(format!("{stem}-{:016x}", hasher.finish()))
}

fn fresh_archive_workspace(archive_path: &Path) -> io::Result<PathBuf> {
    let workspace = archive_workspace_path(archive_path);
    if workspace.exists() {
        std::fs::remove_dir_all(&workspace)?;
    }
    std::fs::create_dir_all(&workspace)?;
    Ok(workspace)
}

fn write_project_archive(workspace: &Path, archive_path: &Path) -> io::Result<()> {
    if let Some(parent) = archive_path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let file_name = archive_path.file_name().ok_or_else(|| io::Error::other("project path has no file name"))?;
    let mut temporary_name = std::ffi::OsString::from(".");
    temporary_name.push(file_name);
    temporary_name.push(".tmp");
    let temporary = archive_path.with_file_name(temporary_name);
    let write_result = (|| -> io::Result<()> {
        let mut zip = ZipWriter::new(File::create(&temporary)?);
        for name in ["settei.json", "source.png", "owner.png"] {
            write_zip_entry(&mut zip, name, &workspace.join(name))?;
        }
        let mut extra_entries = Vec::new();
        collect_archive_files(workspace, &workspace.join("split"), &mut extra_entries)?;
        collect_archive_files(workspace, &workspace.join("masks"), &mut extra_entries)?;
        extra_entries.sort();
        for (name, path) in extra_entries {
            write_zip_entry(&mut zip, &name, &path)?;
        }
        zip.finish().map_err(io::Error::other)?;
        Ok(())
    })();
    if let Err(error) = write_result {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    if let Err(error) = std::fs::rename(&temporary, archive_path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(())
}

fn write_zip_entry(zip: &mut ZipWriter<File>, name: &str, path: &Path) -> io::Result<()> {
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    zip.start_file(name, options).map_err(io::Error::other)?;
    let mut source = File::open(path)?;
    io::copy(&mut source, zip)?;
    Ok(())
}

fn collect_archive_files(workspace: &Path, folder: &Path, entries: &mut Vec<(String, PathBuf)>) -> io::Result<()> {
    if !folder.is_dir() {
        return Ok(());
    }
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            collect_archive_files(workspace, &path, entries)?;
        } else if file_type.is_file() {
            let relative = path.strip_prefix(workspace).map_err(io::Error::other)?;
            let mut name = String::new();
            for component in relative.components() {
                let std::path::Component::Normal(part) = component else { continue };
                if !name.is_empty() {
                    name.push('/');
                }
                name.push_str(&part.to_string_lossy());
            }
            entries.push((name, path));
        }
    }
    Ok(())
}

fn extract_project_archive(archive_path: &Path, workspace: &Path) -> io::Result<()> {
    let mut archive = ZipArchive::new(File::open(archive_path)?).map_err(io::Error::other)?;
    let mut got_meta = false;
    let mut got_source = false;
    let mut got_owner = false;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(io::Error::other)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().map_err(io::Error::other)?.to_string();
        let safe = !name.contains('\\')
            && Path::new(&name)
                .components()
                .all(|component| matches!(component, std::path::Component::Normal(_)));
        if !safe {
            return Err(io::Error::other(format!("project archive has an unsafe path: {name}")));
        }
        match name.as_str() {
            "settei.json" => got_meta = true,
            "source.png" => got_source = true,
            "owner.png" => got_owner = true,
            _ if name.starts_with("split/") || name.starts_with("masks/") => {}
            _ => continue,
        }
        let destination = workspace.join(&name);
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut output = File::create(&destination)?;
        io::copy(&mut entry, &mut output)?;
    }
    if !(got_meta && got_source && got_owner) {
        return Err(io::Error::other("not a Settei project: settei.json, source.png and owner.png are required"));
    }
    Ok(())
}

fn copy_dir_contents(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_contents(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

fn replace_file_atomically(
    final_path: &Path,
    temporary_path: &Path,
    write: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    write(temporary_path)?;
    std::fs::rename(temporary_path, final_path)
}

fn read_png_as(path: &Path, desired_colour: png::ColorType) -> io::Result<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(io::BufReader::new(File::open(path)?));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(io::Error::other)?;
    let mut pixels = vec![0; reader.output_buffer_size().ok_or_else(|| io::Error::other("image too large"))?];
    let frame = reader.next_frame(&mut pixels).map_err(io::Error::other)?;
    pixels.truncate(frame.buffer_size());
    let (width, height) = (frame.width, frame.height);
    let pixel_count = (width * height) as usize;
    let converted = match (frame.color_type, desired_colour) {
        (actual, desired) if actual == desired => pixels,
        (png::ColorType::Rgb, png::ColorType::Rgba) => {
            pixels.chunks(3).flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 255]).collect()
        }
        (png::ColorType::GrayscaleAlpha, png::ColorType::Rgba) => {
            pixels.chunks(2).flat_map(|pixel| [pixel[0], pixel[0], pixel[0], pixel[1]]).collect()
        }
        (png::ColorType::Grayscale, png::ColorType::Rgba) => {
            pixels.iter().flat_map(|&grey| [grey, grey, grey, 255]).collect()
        }
        (colour_type, _) => {
            return Err(io::Error::other(format!(
                "{}: unexpected PNG colour type {colour_type:?}",
                path.display()
            )));
        }
    };
    let channels_per_pixel = if desired_colour == png::ColorType::Rgba { 4 } else { 1 };
    debug_assert_eq!(converted.len(), pixel_count * channels_per_pixel);
    Ok((width, height, converted))
}

fn write_png(
    path: &Path,
    width: u32,
    height: u32,
    colour_type: png::ColorType,
    pixels: &[u8],
) -> io::Result<()> {
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path)?), width, height);
    encoder.set_color(colour_type);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().map_err(io::Error::other)?.write_image_data(pixels).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_doc() -> Doc {
        let mut source_rgba = vec![0u8; 4 * 4 * 4];
        for y in 0..4 {
            for x in 0..2 {
                source_rgba[(y * 4 + x) * 4 + 3] = 255;
            }
        }
        let owner_by_pixel = (0..16).map(|index| if index % 4 < 2 { 0 } else { NO_LAYER }).collect();
        let layers = vec![Layer {
            id: 0,
            name: "body".into(),
            colour_hex: "#ff0000".into(),
            locked: false,
            translucent: false,
            opacity: 100,
        }];
        Doc {
            dir: None,
            project_file: None,
            image_path: String::new(),
            width: 4,
            height: 4,
            source_rgba,
            owner_by_pixel,
            layers,
            translucent_masks: HashMap::new(),
            has_split: true,
            next_layer_id: 1,
            undo_history: Vec::new(),
            has_unsaved_changes: false,
        }
    }

    #[test]
    fn the_brush_only_paints_visible_pixels_and_take_only_removes_its_own() {
        let mut doc = fixture_doc();
        let hair = doc.add_empty_layer("hair", None);
        doc.brush(Brush { layer: hair, mode: BrushMode::Paint, radius: 10.0, opacity: 100, hardness: 100 }, [2.0, 2.0], [2.0, 2.0]);
        assert_eq!(doc.layer_pixel_counts()[hair as usize], 8, "the whole visible half, none of the transparent half");
        doc.brush(Brush { layer: 0, mode: BrushMode::Erase, radius: 10.0, opacity: 100, hardness: 100 }, [2.0, 2.0], [2.0, 2.0]);
        assert_eq!(doc.layer_pixel_counts()[hair as usize], 8, "taking out body pixels leaves hair alone");
        doc.brush(Brush { layer: hair, mode: BrushMode::Erase, radius: 0.5, opacity: 100, hardness: 100 }, [0.5, 0.5], [0.5, 0.5]);
        assert_eq!(doc.unowned_visible_pixel_count(), 1);
    }

    #[test]
    fn a_fast_stroke_leaves_no_gaps() {
        let mut doc = fixture_doc();
        doc.source_rgba.iter_mut().skip(3).step_by(4).for_each(|alpha| *alpha = 255);
        let id = doc.add_empty_layer("line", None);
        doc.brush(Brush { layer: id, mode: BrushMode::Paint, radius: 0.5, opacity: 100, hardness: 100 }, [0.5, 0.5], [3.5, 3.5]);
        for pixel in 0..4 {
            assert_eq!(doc.layer_at_pixel(pixel, pixel), Some(id), "diagonal pixel {pixel}");
        }
    }

    #[test]
    fn undo_restores_pixels_and_layers() {
        let mut doc = fixture_doc();
        let id = doc.add_empty_layer("cape", Some(0));
        doc.assign_selection_with_opacity(id, &[true; 16], 100);
        assert_eq!(doc.layer_pixel_counts()[id as usize], 8);
        doc.delete_layer(id);
        assert!(doc.layer(id).is_none());
        assert!(doc.undo() && doc.undo());
        assert_eq!(doc.layer_pixel_counts()[0], 8);
        assert_eq!(doc.layers.iter().map(|layer| layer.name.as_str()).collect::<Vec<_>>(), ["body", "cape"]);
    }

    fn temporary_folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!(
            "settei-doc-test-{}-{:?}-{name}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn write_test_picture(path: &Path) {
        let pixels: Vec<u8> = (0..24).flat_map(|_| [200, 100, 50, 255]).collect();
        write_png(path, 4, 6, png::ColorType::Rgba, &pixels).unwrap();
    }

    fn archive_entry_names(path: &Path) -> Vec<String> {
        let mut archive = ZipArchive::new(File::open(path).unwrap()).unwrap();
        (0..archive.len())
            .map(|index| archive.by_index(index).unwrap().name().unwrap().to_string())
            .collect()
    }

    #[test]
    fn opening_a_picture_stays_unsaved_until_save_archive_to_creates_one_project_file() {
        let folder = temporary_folder("open-picture");
        let picture = folder.join("art.png");
        write_test_picture(&picture);
        let mut doc = Doc::open_picture(&picture).unwrap();
        assert!(doc.dir.is_none());
        assert!(doc.needs_save());
        assert!(doc.layers.is_empty());
        assert!(!folder.join("art.settei").exists(), "opening a picture does not create a project");
        let project = folder.join("chosen-name.settei");
        doc.save_archive_to(&project).unwrap();
        assert!(project.is_file(), "the project is one .settei file");
        assert_eq!(doc.project_file.as_deref(), Some(project.as_path()));
        assert!(doc.dir.as_deref().is_some_and(|workspace| workspace != project.as_path()));
        assert!(!doc.needs_save());
        let names = archive_entry_names(&project);
        for file in ["settei.json", "source.png", "owner.png"] {
            assert!(names.contains(&file.to_string()), "{file} is in the archive");
        }
        let workspace = doc.dir.clone().unwrap();
        std::fs::create_dir_all(workspace.join("split")).unwrap();
        std::fs::write(workspace.join("split").join("layers.json"), b"{}").unwrap();
        std::fs::create_dir_all(workspace.join("export")).unwrap();
        std::fs::write(workspace.join("export").join("layers.psd"), b"psd").unwrap();
        std::fs::create_dir_all(workspace.join("filled")).unwrap();
        std::fs::write(workspace.join("filled").join("layers.psd"), b"psd").unwrap();
        doc.save().unwrap();
        let names = archive_entry_names(&project);
        assert!(names.contains(&"split/layers.json".to_string()), "split output is in the archive");
        assert!(!names.iter().any(|name| name.starts_with("export/") || name.starts_with("filled/")), "derived output stays out of the archive");
        let reopened = Doc::open(&project).unwrap();
        assert_eq!(reopened.layer_pixel_counts(), doc.layer_pixel_counts());
        assert_eq!(reopened.image_path, doc.image_path);
        assert!(reopened.has_split);
        assert_eq!(reopened.project_file.as_deref(), Some(project.as_path()));
        assert!(!reopened.dir.as_ref().unwrap().join("export").exists());
        assert!(!reopened.dir.as_ref().unwrap().join("filled").exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn save_as_carries_the_split_folder_to_the_new_project_file() {
        let folder = temporary_folder("save-as");
        let picture = folder.join("art.png");
        write_test_picture(&picture);
        let first = folder.join("first.settei");
        let mut doc = Doc::open_picture(&picture).unwrap();
        doc.save_archive_to(&first).unwrap();
        let workspace = doc.dir.clone().unwrap();
        std::fs::create_dir_all(workspace.join("split")).unwrap();
        std::fs::write(workspace.join("split").join("layers.json"), b"{}").unwrap();
        doc.save().unwrap();
        let mut doc = Doc::open(&first).unwrap();
        assert!(doc.has_split);
        let second = folder.join("second.settei");
        doc.save_archive_to(&second).unwrap();
        assert!(second.is_file());
        let reopened = Doc::open(&second).unwrap();
        assert!(reopened.has_split);
        assert!(reopened.dir.unwrap().join("split").join("layers.json").exists(), "the split output moves with the project");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn legacy_project_folders_still_open_and_save_in_place() {
        let folder = temporary_folder("legacy-folder");
        let project = folder.join("old.settei");
        std::fs::create_dir_all(&project).unwrap();
        write_test_picture(&project.join("source.png"));
        write_png(&project.join("owner.png"), 4, 6, png::ColorType::Grayscale, &[0; 24]).unwrap();
        let meta = ProjectMeta {
            version: 1,
            image_path: "art.png".into(),
            width: 4,
            height: 6,
            next_layer_id: 0,
            layers: Vec::new(),
        };
        std::fs::write(project.join("settei.json"), serde_json::to_vec(&meta).unwrap()).unwrap();
        let mut doc = Doc::open(&project).unwrap();
        assert!(doc.project_file.is_none());
        assert_eq!(doc.dir.as_deref(), Some(project.as_path()));
        doc.add_empty_layer("body", None);
        doc.save().unwrap();
        assert!(project.is_dir(), "saving a legacy folder keeps it a folder");
        assert!(std::fs::read_to_string(project.join("settei.json")).unwrap().contains("body"));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn restack_moves_one_step_and_stops_at_the_ends() {
        let mut doc = fixture_doc();
        let a = doc.add_empty_layer("a", None);
        doc.move_layer_in_stack(a, LayerStackDirection::TowardFront);
        assert_eq!(doc.layers.last().unwrap().id, a, "already at the front");
        doc.move_layer_in_stack(a, LayerStackDirection::TowardBack);
        assert_eq!(doc.layers[0].id, a);
        doc.move_layer_in_stack(a, LayerStackDirection::TowardBack);
        assert_eq!(doc.layers[0].id, a, "already at the back");
    }

    #[test]
    fn translucent_soft_brush_preserves_owners_feathers_and_caps_single_stroke_opacity() {
        let mut doc = fixture_doc();
        doc.width = 16;
        doc.height = 16;
        doc.source_rgba = vec![255u8; 16 * 16 * 4];
        doc.owner_by_pixel = vec![0i16; 16 * 16];
        let blush = doc.add_empty_layer("blush", Some(0));
        doc.set_layer_translucent(blush, true);
        let mut stroke = doc.begin_soft_stroke(blush, BrushMode::Paint, 50, 0).unwrap();
        doc.soft_brush(&mut stroke, 5.0, [8.5, 8.5], [8.5, 8.5]);
        doc.soft_brush(&mut stroke, 5.0, [8.5, 8.5], [8.5, 8.5]);
        assert!(doc.owner_by_pixel.iter().all(|&owner| owner == 0), "translucent painting never steals opaque owners");
        let mask = doc.translucent_mask(blush).unwrap();
        let centre = mask[8 * 16 + 8];
        let edge = mask[8 * 16 + 11];
        assert!((i32::from(centre) - 128).abs() <= 1, "single stroke caps at 50% opacity, got {centre}");
        assert!(edge > 0 && edge < centre, "soft brush feathers toward the edge: centre {centre}, edge {edge}");
        let mut second = doc.begin_soft_stroke(blush, BrushMode::Paint, 50, 100).unwrap();
        doc.soft_brush(&mut second, 2.0, [8.5, 8.5], [8.5, 8.5]);
        assert!(doc.translucent_mask(blush).unwrap()[8 * 16 + 8] > centre, "a second stroke builds alpha higher");
        let mut erase = doc.begin_soft_stroke(blush, BrushMode::Erase, 50, 100).unwrap();
        doc.soft_brush(&mut erase, 2.0, [8.5, 8.5], [8.5, 8.5]);
        assert!(doc.translucent_mask(blush).unwrap()[8 * 16 + 8] < 140, "erase lowers alpha smoothly");
        assert!(doc.owner_by_pixel.iter().all(|&owner| owner == 0), "erasing translucent mask leaves body owned");
    }

    #[test]
    fn translucent_layer_converts_undoes_and_round_trips_through_settei_archive() {
        let folder = temporary_folder("translucent-archive");
        let picture = folder.join("art.png");
        write_test_picture(&picture);
        let project = folder.join("art.settei");
        let mut doc = Doc::open_picture(&picture).unwrap();
        let face = doc.add_empty_layer("face", None);
        doc.assign_selection_with_opacity(face, &[true; 24], 100);
        let blush = doc.add_empty_layer("blush", Some(face));
        doc.set_layer_translucent(blush, true);
        doc.set_layer_opacity_without_undo(blush, 60);
        let mut selection = vec![false; 24];
        selection[5] = true;
        selection[6] = true;
        doc.assign_selection_with_opacity(blush, &selection, 50);
        assert_eq!(doc.owner_by_pixel[5], face as i16, "selection into translucent layer keeps underlying owner");
        let mask_before_save = doc.translucent_mask(blush).unwrap().to_vec();
        assert!((i32::from(mask_before_save[5]) - 128).abs() <= 1);
        doc.save_archive_to(&project).unwrap();
        let names = archive_entry_names(&project);
        assert!(names.contains(&format!("masks/{blush}.png")), "archive stores translucent mask: {names:?}");
        let reopened = Doc::open(&project).unwrap();
        let reopened_blush = reopened.layer(blush).unwrap();
        assert!(reopened_blush.translucent);
        assert_eq!(reopened_blush.opacity, 60);
        assert_eq!(reopened.translucent_mask(blush).unwrap(), mask_before_save.as_slice());
        doc.set_layer_translucent(blush, false);
        assert!(!doc.layer(blush).unwrap().translucent);
        assert!(doc.translucent_mask(blush).is_none());
        assert!(doc.undo());
        assert!(doc.layer(blush).unwrap().translucent);
        assert_eq!(doc.translucent_mask(blush).unwrap(), mask_before_save.as_slice());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
