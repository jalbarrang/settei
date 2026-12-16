use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::align::{align_answer, warp_rgb};
use crate::cleanup::{Layer, solid};
use crate::mask::{Connectivity, Mask};
use crate::onnx::Error;
use crate::picture::{Rgba, save_png};
use crate::project::{load_layer_folder, save_layer_folder};
use crate::resample::{Filter, resize_rgba8};

const ENDPOINT: &str = "https://fal.run/fal-ai/nano-banana-pro/edit";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(300);
const MAX_RESPONSE_BYTES: u64 = 64 * 1024 * 1024;
const MARGIN: f64 = 0.3;
const BACKDROP_DISTANCE: f64 = 60.0;
const MAX_BACKDROP_CLASH: f64 = 0.01;
const MAX_LINE_UP_ERROR: f32 = 30.0;
const ANSWER_OPENING: usize = 2;
const ANSWER_EDGE_EROSION: usize = 2;
const FILLED_FOLDER: &str = "filled";
const ANSWER_FOLDER: &str = "nb";
const CACHE_FOLDER: &str = "cache";

#[derive(Clone, Copy)]
struct Backdrop {
    rgb: [u8; 3],
    name: &'static str,
}

const BACKDROPS: [Backdrop; 4] = [
    Backdrop { rgb: [255, 0, 255], name: "magenta" },
    Backdrop { rgb: [0, 255, 0], name: "green" },
    Backdrop { rgb: [0, 0, 255], name: "blue" },
    Backdrop { rgb: [255, 255, 255], name: "white" },
];

#[derive(Serialize, Clone, Debug)]
#[serde(untagged)]
pub enum FillOutcome {
    Filled { tag: String, backdrop: &'static str, line_up_error: f32, added_px: usize },
    Skipped { tag: String, skipped: String },
}

#[derive(Serialize, Clone, Debug)]
pub struct FillSummary {
    pub folder: PathBuf,
    pub layers: Vec<FillOutcome>,
}

fn prompt(tag: &str, others: &[&str], backdrop: &str) -> String {
    format!(
        "Edit this picture: remove everything except the character's {tag}. \
         Remove these completely: {}. \
         Where they covered the {tag}, draw the hidden part of the {tag} so it is complete. \
         Do not move, resize, rotate or redraw the {tag}: it must stay exactly where it is, same pose, \
         same style and colours, same framing. Keep the flat {backdrop} background, no shadow.",
        others.join(", ")
    )
}

fn distance(a: [u8; 3], b: [u8; 3]) -> f64 {
    (0..3).map(|c| (f64::from(a[c]) - f64::from(b[c])).powi(2)).sum::<f64>().sqrt()
}

fn pick_backdrop(colours: &[[u8; 3]]) -> Backdrop {
    let clash = |b: &Backdrop| {
        let near = colours.iter().filter(|&&c| distance(c, b.rgb) < 2.0 * BACKDROP_DISTANCE).count();
        near as f64 / colours.len().max(1) as f64
    };
    BACKDROPS
        .iter()
        .find(|b| clash(b) < MAX_BACKDROP_CLASH)
        .or_else(|| BACKDROPS.iter().min_by(|a, b| clash(a).total_cmp(&clash(b))))
        .copied()
        .unwrap_or(BACKDROPS[0])
}

pub trait HiddenPartPainter {
    fn paint(&self, prompt: &str, picture_png: &[u8]) -> Result<Vec<u8>, Error>;
}

pub struct NanoBanana {
    pub fal_key: String,
}

impl HiddenPartPainter for NanoBanana {
    fn paint(&self, prompt: &str, picture_png: &[u8]) -> Result<Vec<u8>, Error> {
        ask_nano_banana(&self.fal_key, prompt, picture_png)
    }
}

#[derive(Serialize)]
struct EditRequest<'a> {
    prompt: &'a str,
    image_urls: [String; 1],
    num_images: u8,
    aspect_ratio: &'a str,
    resolution: &'a str,
    output_format: &'a str,
    sync_mode: bool,
}

#[derive(Deserialize)]
struct EditReply {
    images: Vec<ReplyImage>,
}

#[derive(Deserialize)]
struct ReplyImage {
    url: String,
}

fn ask_nano_banana(fal_key: &str, prompt: &str, picture_png: &[u8]) -> Result<Vec<u8>, Error> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(REQUEST_TIMEOUT)).https_only(true).build().into();
    let body = EditRequest {
        prompt,
        image_urls: [format!("data:image/png;base64,{}", BASE64.encode(picture_png))],
        num_images: 1,
        aspect_ratio: "auto",
        resolution: "1K",
        output_format: "png",
        sync_mode: true,
    };
    let reply: EditReply = agent
        .post(ENDPOINT)
        .header("Authorization", format!("Key {fal_key}"))
        .send_json(&body)?
        .body_mut()
        .with_config()
        .limit(MAX_RESPONSE_BYTES)
        .read_json()?;
    let url = reply.images.into_iter().next().ok_or("fal.ai sent no image")?.url;
    match url.split_once(";base64,") {
        Some((_, encoded)) if url.starts_with("data:") => Ok(BASE64.decode(encoded)?),
        _ => Ok(agent.get(&url).call()?.body_mut().with_config().limit(MAX_RESPONSE_BYTES).read_to_vec()?),
    }
}

fn encode_png(rgb: &[u8], width: usize, height: usize) -> Result<Vec<u8>, Error> {
    use image::ImageEncoder;
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new(&mut bytes).write_image(rgb, width as u32, height as u32, image::ExtendedColorType::Rgb8)?;
    Ok(bytes)
}

struct CropBox {
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
}

impl CropBox {
    fn around(mask: &Mask) -> Option<CropBox> {
        let on: Vec<usize> = (0..mask.width * mask.height).filter(|&i| mask.get(i)).collect();
        let xs = on.iter().map(|i| i % mask.width);
        let ys = on.iter().map(|i| i / mask.width);
        let (x_min, x_max) = (xs.clone().min()?, xs.max()?);
        let (y_min, y_max) = (ys.clone().min()?, ys.max()?);
        let margin_y = ((y_max - y_min) as f64 * MARGIN) as usize;
        let margin_x = ((x_max - x_min) as f64 * MARGIN) as usize;
        Some(CropBox {
            x0: x_min.saturating_sub(margin_x),
            y0: y_min.saturating_sub(margin_y),
            x1: (x_max + 1 + margin_x).min(mask.width),
            y1: (y_max + 1 + margin_y).min(mask.height),
        })
    }

    fn size(&self) -> (usize, usize) {
        (self.x1 - self.x0, self.y1 - self.y0)
    }

    fn crop_mask(&self, mask: &Mask) -> Mask {
        let (width, height) = self.size();
        Mask::from_fn(width, height, |i| mask.get((i / width + self.y0) * mask.width + i % width + self.x0))
    }
}

fn on_backdrop(picture: &Rgba, backdrop: [u8; 3]) -> Vec<u8> {
    picture
        .pixels
        .as_chunks::<4>().0.iter()
        .flat_map(|p| {
            let alpha = f64::from(p[3]) / 255.0;
            [0, 1, 2].map(|c| (f64::from(p[c]) * alpha + f64::from(backdrop[c]) * (1.0 - alpha)) as u8)
        })
        .collect()
}

fn keep_parts_touching(paint: &Mask, seen: &Mask) -> Mask {
    let (labels, _) = paint.components(Connectivity::Sides);
    let mut keep = vec![false; labels.iter().max().map_or(1, |m| m + 1)];
    for i in 0..labels.len() {
        if seen.get(i) && paint.get(i) {
            keep[labels[i]] = true;
        }
    }
    keep[0] = false;
    Mask::from_fn(paint.width, paint.height, |i| keep[labels[i]])
}

struct FillRequest<'a> {
    source: &'a Rgba,
    names: &'a [String],
    answers: &'a Path,
    painter: &'a dyn HiddenPartPainter,
}

fn fill_layer(request: &FillRequest, layers: &mut [Layer], index: usize) -> Result<FillOutcome, Error> {
    let (tag, image) = (&layers[index].0, &layers[index].1);
    let tag = tag.clone();
    let own = solid(image);
    let Some(area) = CropBox::around(&own) else {
        return Ok(FillOutcome::Skipped { tag, skipped: "the layer is empty".into() });
    };
    let mut front = Mask::new(image.width, image.height);
    for (_, other) in &layers[index + 1..] {
        front = front.or(&solid(other));
    }
    let (width, height) = area.size();
    let crop = image.crop(area.x0, area.y0, area.x1, area.y1);
    let hidden = area.crop_mask(&front);
    let crop_solid = solid(&crop);
    let seen = crop_solid.and_not(&hidden);
    let colours: Vec<[u8; 3]> = (0..crop.pixel_count())
        .filter(|&i| crop_solid.get(i))
        .map(|i| [crop.pixels[i * 4], crop.pixels[i * 4 + 1], crop.pixels[i * 4 + 2]])
        .collect();
    let backdrop = pick_backdrop(&colours);
    let reference = on_backdrop(&request.source.crop(area.x0, area.y0, area.x1, area.y1), backdrop.rgb);
    let file_stem = tag.replace(' ', "-");
    let reference_png = encode_png(&reference, width, height)?;
    std::fs::write(request.answers.join(format!("{file_stem}-in.png")), &reference_png)?;
    let others: Vec<&str> = request.names.iter().filter(|n| **n != tag).map(String::as_str).collect();
    let text = prompt(&tag, &others, backdrop.name);
    let digest = Sha256::new().chain_update(&reference_png).chain_update(text.as_bytes()).finalize();
    let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    let cached = request.answers.join(CACHE_FOLDER).join(format!("{hex}.png"));
    if !cached.exists() {
        let answer = request.painter.paint(&text, &reference_png)?;
        std::fs::write(&cached, answer)?;
    }
    let answer_bytes = std::fs::read(&cached)?;
    std::fs::write(request.answers.join(format!("{file_stem}-out.png")), &answer_bytes)?;
    let answer = image::load_from_memory(&answer_bytes)?.to_rgba8();
    let answer = resize_rgba8(answer.as_raw(), (answer.width() as usize, answer.height() as usize), (width, height), Filter::Lanczos);
    let answer: Vec<u8> = answer.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
    let Some(alignment) = align_answer(&reference, &answer, width, height, &seen) else {
        return Ok(FillOutcome::Skipped { tag, skipped: "nothing of the layer is visible to line up".into() });
    };
    if alignment.mean_error > MAX_LINE_UP_ERROR {
        let skipped = format!("could not line up the answer (difference {:.0})", alignment.mean_error);
        return Ok(FillOutcome::Skipped { tag, skipped });
    }
    let warped = warp_rgb(&answer, width, height, &alignment.transform);
    let warped_picture = Rgba { width, height, pixels: warped.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect() };
    save_png(&request.answers.join(format!("{file_stem}-aligned.png")), &warped_picture)?;
    let paint = Mask::from_fn(width, height, |i| {
        distance([warped[i * 3], warped[i * 3 + 1], warped[i * 3 + 2]], backdrop.rgb) > BACKDROP_DISTANCE
    })
    .open(ANSWER_OPENING);
    let paint = keep_parts_touching(&paint, &seen).erode(ANSWER_EDGE_EROSION);
    let added = paint.and(&hidden);
    let image = &mut layers[index].1;
    for i in 0..width * height {
        let (x, y) = (i % width + area.x0, i / width + area.y0);
        let at = (y * image.width + x) * 4;
        if added.get(i) {
            image.pixels[at..at + 3].copy_from_slice(&warped[i * 3..i * 3 + 3]);
            image.pixels[at + 3] = 255;
        } else if hidden.get(i) {
            image.pixels[at..at + 4].fill(0);
        }
    }
    Ok(FillOutcome::Filled { tag, backdrop: backdrop.name, line_up_error: alignment.mean_error, added_px: added.count() })
}

pub fn fill_hidden_parts(
    project: &Path,
    tags: &[String],
    painter: &dyn HiddenPartPainter,
    progress: &dyn Fn(String),
) -> Result<FillSummary, Error> {
    let (source, mut layers) = load_layer_folder(&project.join("export"))?;
    let names: Vec<String> = layers.iter().map(|(tag, _)| tag.clone()).collect();
    let folder = project.join(FILLED_FOLDER);
    let answers_dir = project.join(format!(".{FILLED_FOLDER}-{ANSWER_FOLDER}"));
    let old_answers = folder.join(ANSWER_FOLDER);
    if old_answers.exists() && !answers_dir.exists() {
        std::fs::rename(&old_answers, &answers_dir)?;
    }
    std::fs::create_dir_all(answers_dir.join(CACHE_FOLDER))?;
    let request = FillRequest { source: &source, names: &names, answers: &answers_dir, painter };
    let mut outcomes = Vec::new();
    for (k, tag) in tags.iter().enumerate() {
        progress(format!("Painting hidden {tag} ({}/{})", k + 1, tags.len()));
        let index = names.iter().position(|n| n == tag).ok_or_else(|| format!("no layer named {tag} in the export"))?;
        outcomes.push(fill_layer(&request, &mut layers, index)?);
    }
    save_layer_folder(&folder, &source, &layers)?;
    std::fs::rename(&answers_dir, folder.join(ANSWER_FOLDER))?;
    Ok(FillSummary { folder, layers: outcomes })
}
