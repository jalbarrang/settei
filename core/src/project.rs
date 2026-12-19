use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder};
use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::cleanup::{self, Layer, SOLID_ALPHA, owners};
use crate::mask::Mask;
use crate::onnx::Error;
use crate::picture::{Rgba, load_picture, save_gray_png, save_png};
use crate::psd::{PsdLayer, encode_psd};
use crate::report::{measure_with_translucent, write_report_page};
use crate::split::Split;

pub const VISIBLE_ALPHA: u8 = SOLID_ALPHA;
pub const PALETTE: [&str; 20] = [
    "#e6194b", "#3cb44b", "#ffe119", "#4363d8", "#f58231", "#911eb4", "#46f0f0", "#f032e6", "#bcf60c", "#fabebe",
    "#008080", "#e6beff", "#9a6324", "#fffac8", "#800000", "#aaffc3", "#808000", "#ffd8b1", "#000075", "#808080",
];
const CHANGED_MIN_GAIN: usize = 50;
const SPLIT_FOLDER: &str = "split";
const EXPORT_FOLDER: &str = "export";
const MASKS_FOLDER: &str = "masks";
const TRANSLUCENT_INPAINT_MIN_ALPHA: f32 = 0.02;
const MIN_INPAINT_KNOWN_PIXELS: usize = 16;
const MIN_INPAINT_KNOWN_RATIO: usize = 5;
const UNMIX_REGULARIZATION: f32 = 0.005;
const MIN_BACKGROUND_ALPHA: f32 = 0.01;

fn default_layer_opacity() -> u8 {
    100
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ProjectLayer {
    pub id: i32,
    pub name: String,
    pub colour: String,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub translucent: bool,
    #[serde(default = "default_layer_opacity")]
    pub opacity: u8,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ProjectMeta {
    pub version: u32,
    pub image: String,
    pub width: usize,
    pub height: usize,
    pub next_id: i32,
    pub layers: Vec<ProjectLayer>,
}

#[derive(Serialize, Deserialize)]
struct LayerListEntry {
    tag: String,
    file: String,
    #[serde(default)]
    pixels: usize,
    #[serde(default)]
    bbox: Option<[usize; 4]>,
    #[serde(default)]
    empty: bool,
    #[serde(default = "visible_by_default")]
    visible: bool,
}

fn visible_by_default() -> bool {
    true
}

#[derive(Serialize, Deserialize)]
struct LayerList {
    #[serde(default = "schema_version")]
    schema_version: u32,
    width: usize,
    height: usize,
    #[serde(default = "back_to_front")]
    stack_order: String,
    source: String,
    layers: Vec<LayerListEntry>,
}

fn schema_version() -> u32 {
    1
}

fn back_to_front() -> String {
    "back_to_front".into()
}

#[derive(Serialize, Clone, Debug)]
pub struct ExportSummary {
    pub folder: PathBuf,
    pub layers: usize,
    pub holes_px: usize,
    pub wrong_px: usize,
    pub outline_px_moved: usize,
    pub holes_filled_px: usize,
}

fn decode_png(bytes: &[u8]) -> Result<Rgba, Error> {
    let rgba = image::load_from_memory(bytes)?.to_rgba8();
    Ok(Rgba { width: rgba.width() as usize, height: rgba.height() as usize, pixels: rgba.into_raw() })
}

fn encode_png(picture: &Rgba) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    PngEncoder::new(&mut bytes).write_image(&picture.pixels, picture.width as u32, picture.height as u32, ExtendedColorType::Rgba8)?;
    Ok(bytes)
}

pub fn load_layer_folder(folder: &Path) -> Result<(Rgba, Vec<Layer>), Error> {
    let list: LayerList = serde_json::from_str(&std::fs::read_to_string(folder.join("layers.json"))?)?;
    let zipped = folder.join("layers.zip");
    let mut archive = if zipped.exists() { Some(ZipArchive::new(File::open(&zipped)?)?) } else { None };
    let mut read = |name: &str| -> Result<Rgba, Error> {
        match archive.as_mut() {
            Some(archive) => {
                let mut bytes = Vec::new();
                archive.by_name(name)?.read_to_end(&mut bytes)?;
                decode_png(&bytes)
            }
            None => decode_png(&std::fs::read(folder.join(name))?),
        }
    };
    let source = read(&list.source)?;
    let mut layers = Vec::new();
    for entry in list.layers.iter().filter(|e| !e.empty) {
        layers.push((entry.tag.clone(), read(&format!("layers/{}", entry.file))?));
    }
    Ok((source, layers))
}

fn bounding_box(image: &Rgba) -> Option<[usize; 4]> {
    let painted: Vec<usize> = (0..image.pixel_count()).filter(|&i| image.alpha(i) > 0).collect();
    if painted.is_empty() {
        return None;
    }
    let xs = painted.iter().map(|i| i % image.width);
    let ys = painted.iter().map(|i| i / image.width);
    Some([xs.clone().min()?, ys.clone().min()?, xs.max()? + 1, ys.max()? + 1])
}

fn layer_list(source: &Rgba, layers: &[Layer]) -> (LayerList, Vec<(usize, [usize; 4])>) {
    let mut entries = Vec::new();
    let mut kept = Vec::new();
    for (index, (tag, image)) in layers.iter().enumerate() {
        let Some(bbox) = bounding_box(image) else { continue };
        let pixels = (0..image.pixel_count()).filter(|&i| image.alpha(i) > 0).count();
        entries.push(LayerListEntry { tag: tag.clone(), file: format!("{tag}.png"), pixels, bbox: Some(bbox), empty: false, visible: true });
        kept.push((index, bbox));
    }
    let list = LayerList {
        schema_version: 1,
        width: source.width,
        height: source.height,
        stack_order: back_to_front(),
        source: "src_img.png".into(),
        layers: entries,
    };
    (list, kept)
}

fn replace_folder(final_folder: &Path, write: impl FnOnce(&Path) -> Result<(), Error>) -> Result<(), Error> {
    let parent = final_folder.parent().ok_or("folder has no parent")?;
    let name = final_folder.file_name().ok_or("folder has no name")?.to_string_lossy();
    let staging = parent.join(format!(".{name}.new"));
    if staging.exists() {
        std::fs::remove_dir_all(&staging)?;
    }
    std::fs::create_dir_all(&staging)?;
    write(&staging)?;
    if final_folder.exists() {
        std::fs::remove_dir_all(final_folder)?;
    }
    std::fs::rename(&staging, final_folder)?;
    Ok(())
}

pub fn save_layer_folder(folder: &Path, source: &Rgba, layers: &[Layer]) -> Result<(), Error> {
    replace_folder(folder, |staging| {
        let (list, kept) = layer_list(source, layers);
        let list_json = serde_json::to_string_pretty(&list)?;
        let mut zip = ZipWriter::new(File::create(staging.join("layers.zip"))?);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zip.start_file("src_img.png", options)?;
        zip.write_all(&encode_png(source)?)?;
        for &(index, _) in &kept {
            let (tag, image) = &layers[index];
            zip.start_file(format!("layers/{tag}.png"), options)?;
            zip.write_all(&encode_png(image)?)?;
        }
        zip.start_file("layers.json", options)?;
        zip.write_all(list_json.as_bytes())?;
        zip.finish()?;
        std::fs::write(staging.join("layers.json"), &list_json)?;
        let psd_layers: Vec<PsdLayer> = kept
            .iter()
            .map(|&(index, bounds)| PsdLayer { name: &layers[index].0, image: &layers[index].1, bounds, visible: true })
            .collect();
        std::fs::write(staging.join("layers.psd"), encode_psd(source.width, source.height, &psd_layers))?;
        Ok(())
    })
}

fn save_split(folder: &Path, split: &Split) -> Result<(), Error> {
    replace_folder(folder, |staging| {
        std::fs::create_dir_all(staging.join("layers"))?;
        save_png(&staging.join("src_img.png"), &split.canvas)?;
        for (tag, image) in &split.layers {
            save_png(&staging.join("layers").join(format!("{tag}.png")), image)?;
        }
        let (list, _) = layer_list(&split.canvas, &split.layers);
        std::fs::write(staging.join("layers.json"), serde_json::to_string_pretty(&list)?)?;
        Ok(())
    })
}

fn read_meta(project: &Path) -> Result<ProjectMeta, Error> {
    Ok(serde_json::from_str(&std::fs::read_to_string(project.join("settei.json"))?)?)
}

pub fn create_project(project: &Path, image: &Path, split: &Split) -> Result<ProjectMeta, Error> {
    std::fs::create_dir_all(project)?;
    save_split(&project.join(SPLIT_FOLDER), split)?;
    let source = &split.canvas;
    save_png(&project.join("source.png"), source)?;
    let raw_owner = owners(&split.layers);
    let owner_png: Vec<u8> = (0..source.pixel_count())
        .map(|i| if source.alpha(i) > VISIBLE_ALPHA { (raw_owner[i] + 1) as u8 } else { 0 })
        .collect();
    save_gray_png(&project.join("owner.png"), source.width, source.height, owner_png)?;
    let meta = ProjectMeta {
        version: 1,
        image: image.to_string_lossy().into_owned(),
        width: source.width,
        height: source.height,
        next_id: split.layers.len() as i32,
        layers: split
            .layers
            .iter()
            .enumerate()
            .map(|(id, (tag, _))| ProjectLayer {
                id: id as i32,
                name: tag.clone(),
                colour: PALETTE[id % PALETTE.len()].into(),
                locked: false,
                translucent: false,
                opacity: default_layer_opacity(),
            })
            .collect(),
    };
    std::fs::write(project.join("settei.json"), serde_json::to_string_pretty(&meta)?)?;
    Ok(meta)
}

pub fn create_empty_project(project: &Path, image: &Path) -> Result<ProjectMeta, Error> {
    std::fs::create_dir_all(project)?;
    let source = load_picture(image)?;
    save_png(&project.join("source.png"), &source)?;
    save_gray_png(&project.join("owner.png"), source.width, source.height, vec![0; source.pixel_count()])?;
    let meta = ProjectMeta {
        version: 1,
        image: image.to_string_lossy().into_owned(),
        width: source.width,
        height: source.height,
        next_id: 0,
        layers: Vec::new(),
    };
    std::fs::write(project.join("settei.json"), serde_json::to_string_pretty(&meta)?)?;
    Ok(meta)
}

fn read_owner_map(project: &Path) -> Result<Vec<i32>, Error> {
    let owner = image::open(project.join("owner.png"))?.to_luma8();
    Ok(owner.into_raw().iter().map(|&v| i32::from(v) - 1).collect())
}

struct TranslucentSpec {
    stack_index: usize,
    name: String,
    opacity: u8,
    mask: Vec<u8>,
}

impl TranslucentSpec {
    fn effective_alpha(&self, pixel_index: usize) -> f32 {
        (f32::from(self.mask[pixel_index]) / 255.0) * (f32::from(self.opacity) / 100.0)
    }
}

struct CompositeSurface {
    rgb: Vec<[f32; 3]>,
    alpha: Vec<f32>,
}

impl CompositeSurface {
    fn blank(pixel_count: usize) -> Self {
        Self { rgb: vec![[0.0; 3]; pixel_count], alpha: vec![0.0; pixel_count] }
    }

    fn blend_over(&mut self, layer: &Rgba) {
        for (i, pixel) in layer.pixels.as_chunks::<4>().0.iter().enumerate() {
            let fg_alpha = f32::from(pixel[3]) / 255.0;
            if fg_alpha <= 0.0 {
                continue;
            }
            let bg_alpha = self.alpha[i];
            let out_alpha = fg_alpha + bg_alpha * (1.0 - fg_alpha);
            if out_alpha <= 0.0 {
                continue;
            }
            let bg_weight = bg_alpha * (1.0 - fg_alpha);
            for (rgb, &source_channel) in self.rgb[i].iter_mut().zip(pixel.iter()) {
                *rgb = (f32::from(source_channel) * fg_alpha + *rgb * bg_weight) / out_alpha;
            }
            self.alpha[i] = out_alpha;
        }
    }
}

fn read_translucent_mask(project: &Path, id: i32, width: usize, height: usize) -> Result<Vec<u8>, Error> {
    let path = project.join(MASKS_FOLDER).join(format!("{id}.png"));
    if !path.exists() {
        return Ok(vec![0; width * height]);
    }
    let mask = image::open(&path)?.to_luma8();
    if mask.width() as usize != width || mask.height() as usize != height {
        return Err(format!("masks/{id}.png does not match the picture size").into());
    }
    Ok(mask.into_raw())
}

fn build_translucent_layer(
    source: &Rgba,
    spec: &TranslucentSpec,
    under: &CompositeSurface,
    front_opaque: &Mask,
) -> Rgba {
    let (width, height) = source.size();
    let mut image = Rgba::new(width, height);
    let mut visible_paint = Mask::new(width, height);
    let mut hidden_paint = Mask::new(width, height);
    for i in 0..source.pixel_count() {
        let eff_alpha = spec.effective_alpha(i);
        let src_alpha = f32::from(source.alpha(i)) / 255.0;
        if eff_alpha <= 0.0 || src_alpha <= 0.0 {
            continue;
        }
        let back_alpha = under.alpha[i];
        let out_alpha = if back_alpha > MIN_BACKGROUND_ALPHA { eff_alpha } else { eff_alpha * src_alpha };
        let alpha_byte = (out_alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        if alpha_byte == 0 {
            continue;
        }
        image.pixels[i * 4 + 3] = alpha_byte;
        if front_opaque.get(i) {
            hidden_paint.set(i, true);
        } else {
            visible_paint.set(i, true);
            if back_alpha > MIN_BACKGROUND_ALPHA {
                let gain = out_alpha / (out_alpha * out_alpha + UNMIX_REGULARIZATION);
                for channel in 0..3 {
                    let src_channel = f32::from(source.pixels[i * 4 + channel]);
                    let back_channel = under.rgb[i][channel];
                    let solved = (back_channel + (src_channel - back_channel) * gain).round().clamp(0.0, 255.0) as u8;
                    image.pixels[i * 4 + channel] = solved;
                }
            } else {
                image.pixels[i * 4..i * 4 + 3].copy_from_slice(&source.pixels[i * 4..i * 4 + 3]);
            }
        }
    }
    if hidden_paint.any() {
        if visible_paint.any() {
            cleanup::inpaint_rgb_preserving_alpha(&mut image, &hidden_paint, &visible_paint);
        } else {
            for i in 0..source.pixel_count() {
                if hidden_paint.get(i) {
                    image.pixels[i * 4..i * 4 + 4].fill(0);
                }
            }
        }
    }
    image
}

fn inpaint_opaque_layers_under_translucent(
    opaque_layers: &mut [Layer],
    opaque_stack_indices: &[usize],
    translucent_specs: &[TranslucentSpec],
) {
    for (opaque_index, &stack_index) in opaque_stack_indices.iter().enumerate() {
        let (width, height) = opaque_layers[opaque_index].1.size();
        let mut cover_in_front = Mask::new(width, height);
        for spec in translucent_specs.iter().filter(|spec| spec.stack_index > stack_index) {
            for i in 0..width * height {
                if spec.effective_alpha(i) > TRANSLUCENT_INPAINT_MIN_ALPHA {
                    cover_in_front.set(i, true);
                }
            }
        }
        if !cover_in_front.any() {
            continue;
        }
        let layer_image = &mut opaque_layers[opaque_index].1;
        let solid_mask = cleanup::solid(layer_image);
        let target = solid_mask.and(&cover_in_front);
        if !target.any() {
            continue;
        }
        let known = solid_mask.and_not(&cover_in_front);
        let known_count = known.count();
        if known_count >= MIN_INPAINT_KNOWN_PIXELS && known_count * MIN_INPAINT_KNOWN_RATIO >= solid_mask.count() {
            cleanup::inpaint_rgb_preserving_alpha(layer_image, &target, &known);
        }
    }
}

fn front_opaque_masks_by_stack_index(
    total_layer_count: usize,
    opaque_layers: &[Layer],
    opaque_stack_indices: &[usize],
    size: (usize, usize),
) -> Vec<Mask> {
    let (width, height) = size;
    let mut opaque_at_slot: Vec<Option<usize>> = vec![None; total_layer_count];
    for (opaque_index, &stack_index) in opaque_stack_indices.iter().enumerate() {
        opaque_at_slot[stack_index] = Some(opaque_index);
    }
    let mut front_opaque = Mask::new(width, height);
    let mut masks = vec![Mask::new(width, height); total_layer_count];
    for stack_index in (0..total_layer_count).rev() {
        masks[stack_index] = front_opaque.clone();
        if let Some(opaque_index) = opaque_at_slot[stack_index] {
            front_opaque = front_opaque.or(&cleanup::solid(&opaque_layers[opaque_index].1));
        }
    }
    masks
}

fn assemble_layers_with_translucent(
    source: &Rgba,
    opaque_layers: Vec<Layer>,
    opaque_stack_indices: &[usize],
    translucent_specs: &[TranslucentSpec],
    total_layer_count: usize,
) -> (Vec<Layer>, Vec<bool>) {
    let front_opaque = front_opaque_masks_by_stack_index(
        total_layer_count,
        &opaque_layers,
        opaque_stack_indices,
        source.size(),
    );
    let mut opaque_slots: Vec<Option<Layer>> = opaque_layers.into_iter().map(Some).collect();
    let mut opaque_at_slot: Vec<Option<usize>> = vec![None; total_layer_count];
    for (opaque_index, &stack_index) in opaque_stack_indices.iter().enumerate() {
        opaque_at_slot[stack_index] = Some(opaque_index);
    }
    let mut translucent_at_slot: Vec<Option<usize>> = vec![None; total_layer_count];
    for (spec_index, spec) in translucent_specs.iter().enumerate() {
        translucent_at_slot[spec.stack_index] = Some(spec_index);
    }
    let mut under = CompositeSurface::blank(source.pixel_count());
    let mut assembled = Vec::with_capacity(total_layer_count);
    let mut translucent_flags = Vec::with_capacity(total_layer_count);
    for stack_index in 0..total_layer_count {
        if let Some(opaque_index) = opaque_at_slot[stack_index] {
            if let Some(layer) = opaque_slots[opaque_index].take() {
                under.blend_over(&layer.1);
                assembled.push(layer);
                translucent_flags.push(false);
            }
        } else if let Some(spec_index) = translucent_at_slot[stack_index] {
            let spec = &translucent_specs[spec_index];
            let image = build_translucent_layer(source, spec, &under, &front_opaque[stack_index]);
            under.blend_over(&image);
            assembled.push((spec.name.clone(), image));
            translucent_flags.push(true);
        }
    }
    (assembled, translucent_flags)
}

pub struct BuiltLayers {
    pub source: Rgba,
    pub layers: Vec<Layer>,
    pub changed: Vec<(String, Mask)>,
    translucent_specs: Vec<TranslucentSpec>,
    opaque_stack_indices: Vec<usize>,
    total_layer_count: usize,
}

pub fn build_layers(project: &Path) -> Result<BuiltLayers, Error> {
    let meta = read_meta(project)?;
    let split_folder = project.join(SPLIT_FOLDER);
    let (source, raw) = if split_folder.join("layers.json").exists() {
        load_layer_folder(&split_folder)?
    } else {
        (load_picture(&project.join("source.png"))?, Vec::new())
    };
    let (width, height) = source.size();
    let raw_owner = owners(&raw);
    let owner = read_owner_map(project)?;
    if owner.len() != source.pixel_count() {
        return Err("owner.png does not match the picture size".into());
    }
    let rank_of = |id: i32| meta.layers.iter().position(|l| l.id == id && !l.translucent);
    let own_rank: Vec<i64> = owner.iter().map(|&id| rank_of(id).map_or(-1, |r| r as i64)).collect();
    let mut layers = Vec::with_capacity(meta.layers.len());
    let mut opaque_stack_indices = Vec::with_capacity(meta.layers.len());
    let mut translucent_specs = Vec::new();
    let mut changed = Vec::new();
    for (rank, layer) in meta.layers.iter().enumerate() {
        let id = layer.id;
        if layer.translucent {
            let mask = read_translucent_mask(project, id, width, height)?;
            translucent_specs.push(TranslucentSpec {
                stack_index: rank,
                name: layer.name.clone(),
                opacity: layer.opacity.min(100),
                mask,
            });
            continue;
        }
        let from_model = usize::try_from(id).ok().and_then(|i| raw.get(i)).map(|(_, image)| image);
        let mut image = from_model.cloned().unwrap_or_else(|| Rgba::new(width, height));
        let mine = Mask::from_fn(width, height, |i| owner[i] == id);
        let drop = Mask::from_fn(width, height, |i| {
            let lost = from_model.is_some() && raw_owner[i] == id && !mine.get(i);
            let behind = own_rank[i] >= 0 && own_rank[i] < rank as i64 && !mine.get(i);
            lost || behind
        });
        for i in 0..source.pixel_count() {
            if mine.get(i) {
                image.pixels[i * 4..i * 4 + 4].copy_from_slice(&source.pixels[i * 4..i * 4 + 4]);
            } else if drop.get(i) {
                image.pixels[i * 4..i * 4 + 4].fill(0);
            }
        }
        let gained = Mask::from_fn(width, height, |i| mine.get(i) && (from_model.is_none() || raw_owner[i] != id)).count();
        if gained > CHANGED_MIN_GAIN || from_model.is_none() {
            changed.push((layer.name.clone(), mine));
        }
        layers.push((layer.name.clone(), image));
        opaque_stack_indices.push(rank);
    }
    Ok(BuiltLayers {
        source,
        layers,
        changed,
        translucent_specs,
        opaque_stack_indices,
        total_layer_count: meta.layers.len(),
    })
}

pub fn export_project(project: &Path) -> Result<ExportSummary, Error> {
    let BuiltLayers {
        source,
        mut layers,
        changed,
        translucent_specs,
        opaque_stack_indices,
        total_layer_count,
    } = build_layers(project)?;
    let (width, height) = source.size();
    let mut translucent_cover = Mask::new(width, height);
    for spec in &translucent_specs {
        for i in 0..width * height {
            if spec.effective_alpha(i) > TRANSLUCENT_INPAINT_MIN_ALPHA {
                translucent_cover.set(i, true);
            }
        }
    }
    cleanup::drop_specks(&mut layers);
    cleanup::fix_copies(&mut layers);
    let changed_names: Vec<String> = changed.iter().map(|(name, _)| name.clone()).collect();
    let moved = cleanup::give_outlines(&source, &mut layers, &changed_names);
    let filled = cleanup::fill_holes_outside(&source, &mut layers, &translucent_cover);
    cleanup::underpaint(&mut layers, &changed);
    cleanup::drop_specks(&mut layers);
    let (all_layers, all_translucent) = if translucent_specs.is_empty() {
        let flags = vec![false; layers.len()];
        (layers, flags)
    } else {
        inpaint_opaque_layers_under_translucent(&mut layers, &opaque_stack_indices, &translucent_specs);
        assemble_layers_with_translucent(&source, layers, &opaque_stack_indices, &translucent_specs, total_layer_count)
    };
    let folder = project.join(EXPORT_FOLDER);
    save_layer_folder(&folder, &source, &all_layers)?;
    let mut kept = Vec::new();
    let mut kept_translucent = Vec::new();
    for (layer, is_translucent) in all_layers.into_iter().zip(all_translucent) {
        if bounding_box(&layer.1).is_some() {
            kept.push(layer);
            kept_translucent.push(is_translucent);
        }
    }
    let (report, maps) = measure_with_translucent(&source, &kept, &kept_translucent);
    write_report_page(&folder.join("report"), &source, &kept, &report, &maps)?;
    Ok(ExportSummary {
        folder,
        layers: report.layers,
        holes_px: report.holes_px,
        wrong_px: report.wrong_px,
        outline_px_moved: moved,
        holes_filled_px: filled,
    })
}
