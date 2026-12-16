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
use crate::report::{measure, write_report_page};
use crate::split::Split;

pub const VISIBLE_ALPHA: u8 = SOLID_ALPHA;
pub const PALETTE: [&str; 20] = [
    "#e6194b", "#3cb44b", "#ffe119", "#4363d8", "#f58231", "#911eb4", "#46f0f0", "#f032e6", "#bcf60c", "#fabebe",
    "#008080", "#e6beff", "#9a6324", "#fffac8", "#800000", "#aaffc3", "#808000", "#ffd8b1", "#000075", "#808080",
];
const CHANGED_MIN_GAIN: usize = 50;
const SPLIT_FOLDER: &str = "split";
const EXPORT_FOLDER: &str = "export";

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ProjectLayer {
    pub id: i32,
    pub name: String,
    pub colour: String,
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
            .map(|(id, (tag, _))| ProjectLayer { id: id as i32, name: tag.clone(), colour: PALETTE[id % PALETTE.len()].into() })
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

pub struct BuiltLayers {
    pub source: Rgba,
    pub layers: Vec<Layer>,
    pub changed: Vec<(String, Mask)>,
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
    let rank_of = |id: i32| meta.layers.iter().position(|l| l.id == id);
    let own_rank: Vec<i64> = owner.iter().map(|&id| rank_of(id).map_or(-1, |r| r as i64)).collect();
    let mut layers = Vec::with_capacity(meta.layers.len());
    let mut changed = Vec::new();
    for (rank, layer) in meta.layers.iter().enumerate() {
        let id = layer.id;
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
    }
    Ok(BuiltLayers { source, layers, changed })
}

pub fn export_project(project: &Path) -> Result<ExportSummary, Error> {
    let BuiltLayers { source, mut layers, changed } = build_layers(project)?;
    cleanup::drop_specks(&mut layers);
    cleanup::fix_copies(&mut layers);
    let changed_names: Vec<String> = changed.iter().map(|(name, _)| name.clone()).collect();
    let moved = cleanup::give_outlines(&source, &mut layers, &changed_names);
    let filled = cleanup::fill_holes(&source, &mut layers);
    cleanup::underpaint(&mut layers, &changed);
    cleanup::drop_specks(&mut layers);
    let folder = project.join(EXPORT_FOLDER);
    save_layer_folder(&folder, &source, &layers)?;
    let kept: Vec<Layer> = layers.into_iter().filter(|(_, image)| bounding_box(image).is_some()).collect();
    let (report, maps) = measure(&source, &kept);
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
