use std::path::{Path, PathBuf};

use ort::session::Session;
use ort::value::TensorRef;

use crate::background::{is_opaque, remove_plain_background};
use crate::onnx::{Error, Interface, default_threads, find_model_file, load_checked_model};
use crate::picture::Rgba;
use crate::resample::{Filter, resize_f32, resize_rgba8};

pub const BODY_TAGS: [&str; 13] = [
    "front hair", "back hair", "head", "neck", "neckwear", "topwear", "handwear", "bottomwear", "legwear",
    "footwear", "tail", "wings", "objects",
];
pub const HEAD_TAGS: [&str; 11] = [
    "headwear", "face", "irides", "eyebrow", "eyewhite", "eyelash", "eyewear", "ears", "earwear", "nose", "mouth",
];
pub const DRAW_ORDER: [&str; 24] = [
    "wings", "back hair", "tail", "legwear", "footwear", "bottomwear", "topwear", "neck", "neckwear", "handwear",
    "head", "ears", "earwear", "face", "nose", "mouth", "eyewhite", "irides", "eyelash", "eyebrow", "eyewear",
    "front hair", "headwear", "objects",
];
const BODY: Interface = Interface { model: "i-See-through body", inputs: &["src"], outputs: &[] };
const HEAD: Interface = Interface { model: "i-See-through head", inputs: &["src"], outputs: &[] };
const REFINER: Interface = Interface { model: "i-See-through refiner", inputs: &["tile_in"], outputs: &[] };

const CANVAS_LONG_SIDE: f64 = 1024.0;
const CANVAS_MARGIN: f64 = 0.02;
const CANVAS_STEP: f64 = 64.0;
const MAX_CANVAS_PIXELS: usize = 40_000_000;
const BODY_INPUT: (usize, usize) = (192, 384);
const HEAD_INPUT: usize = 192;
const HEAD_LAYER_INDEX: usize = 2;
const HEAD_ALPHA_THRESHOLD: f32 = (15.0f64 / 255.0) as f32;
const MIN_HEAD_PIXELS: usize = 4;
const REFINER_FACTOR: f32 = 4.0;
const REFINER_TILE: usize = 256;
const REFINER_OVERLAP: usize = 32;
const REFINER_CHANNELS: usize = 12;
const EMPTY_ALPHA: f32 = 0.005;
const ALPHA_EPSILON: f32 = 1e-3;
const SOLID_ALPHA: u8 = 127;
const MIN_LAYER_PIXELS: usize = 30;

pub fn tag_index(tag: &str) -> Option<usize> {
    BODY_TAGS.iter().chain(HEAD_TAGS.iter()).position(|t| *t == tag)
}

const TAG_COUNT: usize = BODY_TAGS.len() + HEAD_TAGS.len();

#[derive(Clone)]
struct Planes {
    width: usize,
    height: usize,
    data: Vec<f32>,
}

impl Planes {
    fn zeros(width: usize, height: usize) -> Planes {
        Planes { width, height, data: vec![0.0; 4 * width * height] }
    }

    fn plane(&self, channel: usize) -> &[f32] {
        let n = self.width * self.height;
        &self.data[channel * n..(channel + 1) * n]
    }

    fn plane_mut(&mut self, channel: usize) -> &mut [f32] {
        let n = self.width * self.height;
        &mut self.data[channel * n..(channel + 1) * n]
    }

    fn alpha(&self) -> &[f32] {
        self.plane(3)
    }

    fn max_alpha(&self) -> f32 {
        self.alpha().iter().copied().fold(f32::MIN, f32::max)
    }

    fn crop(&self, x0: usize, y0: usize, x1: usize, y1: usize) -> Planes {
        let mut out = Planes::zeros(x1 - x0, y1 - y0);
        for c in 0..4 {
            let source = self.plane(c);
            let target = out.plane_mut(c);
            for y in y0..y1 {
                target[(y - y0) * (x1 - x0)..(y - y0 + 1) * (x1 - x0)]
                    .copy_from_slice(&source[y * self.width + x0..y * self.width + x1]);
            }
        }
        out
    }

    fn paste(&mut self, other: &Planes, x0: usize, y0: usize) {
        let width = self.width;
        for c in 0..4 {
            let source = other.plane(c).to_vec();
            let target = self.plane_mut(c);
            for y in 0..other.height {
                target[(y + y0) * width + x0..(y + y0) * width + x0 + other.width]
                    .copy_from_slice(&source[y * other.width..(y + 1) * other.width]);
            }
        }
    }

    fn premultiplied(&self) -> [Vec<f32>; 4] {
        let alpha = self.alpha();
        let tint = |c: usize| self.plane(c).iter().zip(alpha).map(|(v, a)| v * a).collect::<Vec<f32>>();
        [tint(0), tint(1), tint(2), alpha.to_vec()]
    }

    fn from_premultiplied(width: usize, height: usize, channels: [Vec<f32>; 4]) -> Planes {
        let [r, g, b, a] = channels;
        let alpha: Vec<f32> = a.iter().map(|v| v.clamp(0.0, 1.0)).collect();
        let mut out = Planes::zeros(width, height);
        for (c, tinted) in [r, g, b].into_iter().enumerate() {
            let plane = out.plane_mut(c);
            for i in 0..tinted.len() {
                plane[i] = if alpha[i] > ALPHA_EPSILON { tinted[i] / alpha[i].max(ALPHA_EPSILON) } else { tinted[i] };
            }
        }
        out.plane_mut(3).copy_from_slice(&alpha);
        out
    }
}

fn python_round(value: f64) -> usize {
    value.round_ties_even() as usize
}

struct Letterbox {
    frame: Rgba,
    scale: f64,
    offset: (usize, usize),
    inner: (usize, usize),
}

fn letterbox(picture: &Rgba, (width, height): (usize, usize)) -> Letterbox {
    let scale = (height as f64 / picture.height as f64).min(width as f64 / picture.width as f64);
    let inner_width = python_round(picture.width as f64 * scale).max(1);
    let inner_height = python_round(picture.height as f64 * scale).max(1);
    let offset = ((width - inner_width) / 2, (height - inner_height) / 2);
    let resized = resize_rgba8(&picture.pixels, picture.size(), (inner_width, inner_height), Filter::Lanczos);
    let mut frame = Rgba::new(width, height);
    frame.paste(&Rgba { width: inner_width, height: inner_height, pixels: resized }, offset.0, offset.1);
    Letterbox { frame, scale, offset, inner: (inner_width, inner_height) }
}

pub fn model_canvas(picture: &Rgba) -> Result<Rgba, Error> {
    let visible: Vec<(usize, usize)> = (0..picture.pixel_count())
        .filter(|&i| picture.alpha(i) > 0)
        .map(|i| (i % picture.width, i / picture.width))
        .collect();
    if visible.is_empty() {
        return Err("the picture is fully transparent".into());
    }
    let margin = (CANVAS_MARGIN * picture.width.max(picture.height) as f64) as usize;
    let x_min = visible.iter().map(|p| p.0).min().unwrap_or(0);
    let x_max = visible.iter().map(|p| p.0).max().unwrap_or(0);
    let y_min = visible.iter().map(|p| p.1).min().unwrap_or(0);
    let y_max = visible.iter().map(|p| p.1).max().unwrap_or(0);
    let crop = picture.crop(
        x_min.saturating_sub(margin),
        y_min.saturating_sub(margin),
        (x_max + 1 + margin).min(picture.width),
        (y_max + 1 + margin).min(picture.height),
    );
    let scale = crop.width.max(crop.height) as f64 / CANVAS_LONG_SIDE;
    let canvas_height = ((crop.height as f64 / scale / CANVAS_STEP).ceil() * CANVAS_STEP) as usize;
    let canvas_width = ((crop.width as f64 / scale / CANVAS_STEP).ceil() * CANVAS_STEP) as usize;
    let padded_height = python_round(canvas_height as f64 * scale);
    let padded_width = python_round(canvas_width as f64 * scale);
    if padded_width * padded_height > MAX_CANVAS_PIXELS {
        return Err("the picture's aspect ratio is too extreme".into());
    }
    let mut padded = Rgba::new(padded_width.max(crop.width), padded_height.max(crop.height));
    padded.paste(&crop, (padded_width.saturating_sub(crop.width)) / 2, (padded_height.saturating_sub(crop.height)) / 2);
    let padded = padded.crop(0, 0, padded_width, padded_height);
    let filter = if scale > 1.0 { Filter::Lanczos } else { Filter::Bilinear };
    let pixels = resize_rgba8(&padded.pixels, padded.size(), (canvas_width, canvas_height), filter);
    Ok(Rgba { width: canvas_width, height: canvas_height, pixels })
}

fn resize_layer(layer: &Planes, width: usize, height: usize) -> Planes {
    let channels = layer
        .premultiplied()
        .map(|c| resize_f32(&c, (layer.width, layer.height), (width, height), Filter::Bilinear));
    let mut out = Planes::from_premultiplied(width, height, channels);
    for c in 0..3 {
        out.plane_mut(c).iter_mut().for_each(|v| *v = v.clamp(0.0, 1.0));
    }
    out
}

fn to_refiner_scale(layer: &Planes) -> Planes {
    let (width, height) = (layer.width, layer.height);
    let small_width = ((width as f32 / REFINER_FACTOR).round_ties_even() as usize).max(1);
    let small_height = ((height as f32 / REFINER_FACTOR).round_ties_even() as usize).max(1);
    let small = layer
        .premultiplied()
        .map(|c| resize_f32(&c, (width, height), (small_width, small_height), Filter::Box));
    let small = Planes::from_premultiplied(small_width, small_height, small);
    let mut out = Planes::zeros(width, height);
    for c in 0..4 {
        let up = resize_f32(small.plane(c), (small_width, small_height), (width, height), Filter::Bilinear);
        out.plane_mut(c).iter_mut().zip(up).for_each(|(o, v)| *o = v.clamp(0.0, 1.0));
    }
    out
}

fn chw_from_rgba(picture: &Rgba) -> Vec<f32> {
    let n = picture.pixel_count();
    let mut out = vec![0f32; 4 * n];
    for (i, pixel) in picture.pixels.as_chunks::<4>().0.iter().enumerate() {
        for c in 0..4 {
            out[c * n + i] = f32::from(pixel[c]) / 255.0;
        }
    }
    out
}

fn run_student(session: &mut Session, input: &Rgba, layer_count: usize) -> Result<Vec<Planes>, Error> {
    let chw = chw_from_rgba(input);
    let outputs = session.run(ort::inputs![
        "src" => TensorRef::from_array_view(([1usize, 4, input.height, input.width], &chw[..]))?
    ])?;
    let (shape, values) = outputs[0].try_extract_tensor::<f32>()?;
    let (height, width) = (shape[shape.len() - 2] as usize, shape[shape.len() - 1] as usize);
    let plane = 4 * width * height;
    Ok((0..layer_count)
        .map(|k| Planes { width, height, data: values[k * plane..(k + 1) * plane].to_vec() })
        .collect())
}

fn head_crop_box((image_width, image_height): (usize, usize), [x, y, w, h]: [usize; 4]) -> [usize; 4] {
    let (iw, ih, x, y, w, h) = (image_width as i64, image_height as i64, x as i64, y as i64, w as i64, h as i64);
    let (mut x1, mut y1, mut x2, mut y2) = (x, y, x + w, y + h);
    if w < iw / 2 {
        let pad = (iw - x - w).min(x).min(w / 5);
        x1 = (x - pad).max(0).min(iw);
        x2 = (x + w + pad).max(0).min(iw);
    }
    if h < ih / 2 {
        let pad = (ih - y - h).min(y).min(h / 5);
        y1 = (y - pad).max(0).min(ih);
        y2 = (y + h + pad).max(0).min(ih);
    }
    [x1 as usize, y1 as usize, x2 as usize, y2 as usize]
}

fn coarse_layers(canvas: &Rgba, body: &mut Session, head: &mut Session) -> Result<Vec<Planes>, Error> {
    let (width, height) = canvas.size();
    let boxed = letterbox(canvas, BODY_INPUT);
    let (ox, oy) = boxed.offset;
    let (inner_width, inner_height) = boxed.inner;
    let body_out = run_student(body, &boxed.frame, BODY_TAGS.len())?;
    let body_inner: Vec<Planes> = body_out.iter().map(|l| l.crop(ox, oy, ox + inner_width, oy + inner_height)).collect();
    let mut layers: Vec<Planes> = body_inner.iter().map(|l| resize_layer(l, width, height)).collect();
    let head_alpha = body_inner[HEAD_LAYER_INDEX].alpha();
    let head_pixels: Vec<(usize, usize)> = (0..head_alpha.len())
        .filter(|&i| head_alpha[i] > HEAD_ALPHA_THRESHOLD)
        .map(|i| (i % inner_width, i / inner_width))
        .collect();
    let mut head_layers = vec![Planes::zeros(width, height); HEAD_TAGS.len()];
    if head_pixels.len() >= MIN_HEAD_PIXELS {
        let x_min = head_pixels.iter().map(|p| p.0).min().unwrap_or(0);
        let x_max = head_pixels.iter().map(|p| p.0).max().unwrap_or(0);
        let y_min = head_pixels.iter().map(|p| p.1).min().unwrap_or(0);
        let y_max = head_pixels.iter().map(|p| p.1).max().unwrap_or(0);
        let s = boxed.scale;
        let [x1, y1, x2, y2] = head_crop_box(
            (width, height),
            [
                (x_min as f64 / s) as usize,
                (y_min as f64 / s) as usize,
                ((x_max + 1 - x_min) as f64 / s) as usize,
                ((y_max + 1 - y_min) as f64 / s) as usize,
            ],
        );
        let crop = canvas.crop(x1, y1, x2, y2);
        let side = crop.width.max(crop.height);
        let (pad_y, pad_x) = ((side - crop.height) / 2, (side - crop.width) / 2);
        let mut square = Rgba::new(side, side);
        square.paste(&crop, pad_x, pad_y);
        let input = Rgba {
            width: HEAD_INPUT,
            height: HEAD_INPUT,
            pixels: resize_rgba8(&square.pixels, (side, side), (HEAD_INPUT, HEAD_INPUT), Filter::Lanczos),
        };
        for (k, layer) in run_student(head, &input, HEAD_TAGS.len())?.iter().enumerate() {
            let up = resize_layer(layer, side, side).crop(pad_x, pad_y, pad_x + crop.width, pad_y + crop.height);
            head_layers[k].paste(&up, x1, y1);
        }
    }
    layers.extend(head_layers);
    Ok(layers)
}

fn ramp(overlap: usize) -> Vec<f32> {
    let steps = overlap + 1;
    (1..=overlap).map(|i| (i as f64 / steps as f64) as f32).collect()
}

struct TileEdges {
    top: bool,
    bottom: bool,
    left: bool,
    right: bool,
}

fn feather(&TileEdges { top, bottom, left, right }: &TileEdges) -> Vec<f32> {
    let ramp = ramp(REFINER_OVERLAP);
    let edge = |first: bool, last: bool| {
        let mut w = vec![1f32; REFINER_TILE];
        if !first {
            w[..REFINER_OVERLAP].copy_from_slice(&ramp);
        }
        if !last {
            for (i, v) in ramp.iter().rev().enumerate() {
                w[REFINER_TILE - REFINER_OVERLAP + i] = *v;
            }
        }
        w
    };
    let (wy, wx) = (edge(top, bottom), edge(left, right));
    wy.iter().flat_map(|y| wx.iter().map(move |x| y * x)).collect()
}

fn tile_positions(length: usize) -> Vec<usize> {
    if length <= REFINER_TILE {
        return vec![0];
    }
    let mut positions: Vec<usize> = (0..length - REFINER_TILE).step_by(REFINER_TILE - REFINER_OVERLAP).collect();
    if positions.last() != Some(&(length - REFINER_TILE)) {
        positions.push(length - REFINER_TILE);
    }
    positions
}

fn pad_edge(plane: &[f32], width: usize, height: usize, padded_width: usize, padded_height: usize) -> Vec<f32> {
    let mut out = vec![0f32; padded_width * padded_height];
    for y in 0..padded_height {
        for x in 0..padded_width {
            out[y * padded_width + x] = plane[y.min(height - 1) * width + x.min(width - 1)];
        }
    }
    out
}

struct RefinerInputs<'a> {
    source: &'a [f32],
    coarse: &'a Planes,
    others_max: &'a [f32],
    alpha_sum: &'a [f32],
}

fn refine_layer(session: &mut Session, inputs: &RefinerInputs) -> Result<Planes, Error> {
    let (width, height) = (inputs.coarse.width, inputs.coarse.height);
    let (padded_width, padded_height) = (width.max(REFINER_TILE), height.max(REFINER_TILE));
    let pad = |plane: &[f32]| pad_edge(plane, width, height, padded_width, padded_height);
    let n = width * height;
    let source: Vec<Vec<f32>> = (0..4).map(|c| pad(&inputs.source[c * n..(c + 1) * n])).collect();
    let coarse: Vec<Vec<f32>> = (0..4).map(|c| pad(inputs.coarse.plane(c))).collect();
    let others_max = pad(inputs.others_max);
    let alpha_sum = pad(inputs.alpha_sum);
    let phase = |len: usize| -> Vec<f32> {
        (0..len).map(|i| (((i as f32 + 0.5) / REFINER_FACTOR) % 1.0) * 2.0 - 1.0).collect()
    };
    let (phase_y, phase_x) = (phase(padded_height), phase(padded_width));
    let (rows, columns) = (tile_positions(padded_height), tile_positions(padded_width));
    let mut accumulated = vec![0f32; 4 * padded_width * padded_height];
    let mut weights = vec![0f32; padded_width * padded_height];
    let tile_area = REFINER_TILE * REFINER_TILE;
    let mut tile = vec![0f32; REFINER_CHANNELS * tile_area];
    for (row_index, &y0) in rows.iter().enumerate() {
        for (column_index, &x0) in columns.iter().enumerate() {
            let weight = feather(&TileEdges {
                top: row_index == 0,
                bottom: row_index == rows.len() - 1,
                left: column_index == 0,
                right: column_index == columns.len() - 1,
            });
            let at = |ty: usize, tx: usize| (y0 + ty) * padded_width + x0 + tx;
            for ty in 0..REFINER_TILE {
                for tx in 0..REFINER_TILE {
                    weights[at(ty, tx)] += weight[ty * REFINER_TILE + tx];
                }
            }
            let tile_alpha_max = (0..REFINER_TILE)
                .flat_map(|ty| (0..REFINER_TILE).map(move |tx| (ty, tx)))
                .map(|(ty, tx)| coarse[3][at(ty, tx)])
                .fold(f32::MIN, f32::max);
            if tile_alpha_max < EMPTY_ALPHA {
                continue;
            }
            for ty in 0..REFINER_TILE {
                for tx in 0..REFINER_TILE {
                    let i = ty * REFINER_TILE + tx;
                    let p = at(ty, tx);
                    for c in 0..4 {
                        tile[c * tile_area + i] = source[c][p];
                        tile[(4 + c) * tile_area + i] = coarse[c][p];
                    }
                    tile[8 * tile_area + i] = others_max[p];
                    tile[9 * tile_area + i] = alpha_sum[p];
                    tile[10 * tile_area + i] = phase_y[y0 + ty];
                    tile[11 * tile_area + i] = phase_x[x0 + tx];
                }
            }
            let outputs = session.run(ort::inputs![
                "tile_in" => TensorRef::from_array_view(([1usize, REFINER_CHANNELS, REFINER_TILE, REFINER_TILE], &tile[..]))?
            ])?;
            let (_, refined) = outputs[0].try_extract_tensor::<f32>()?;
            for c in 0..4 {
                for ty in 0..REFINER_TILE {
                    for tx in 0..REFINER_TILE {
                        let i = ty * REFINER_TILE + tx;
                        accumulated[c * padded_width * padded_height + at(ty, tx)] += refined[c * tile_area + i] * weight[i];
                    }
                }
            }
        }
    }
    let mut out = Planes::zeros(width, height);
    for c in 0..4 {
        let plane = out.plane_mut(c);
        for y in 0..height {
            for x in 0..width {
                let p = y * padded_width + x;
                plane[y * width + x] = accumulated[c * padded_width * padded_height + p] / weights[p].max(1e-6);
            }
        }
    }
    Ok(out)
}

fn is_close(a: f32, b: f32) -> bool {
    (f64::from(a) - f64::from(b)).abs() <= 1e-8 + 1e-5 * f64::from(b).abs()
}

fn refined_layers(refiner: &mut Session, source: &[f32], coarse: &[Planes]) -> Result<Vec<Planes>, Error> {
    let scaled: Vec<Planes> = coarse.iter().map(to_refiner_scale).collect();
    let n = scaled[0].width * scaled[0].height;
    let counted: Vec<usize> = (0..TAG_COUNT).filter(|&k| k != HEAD_LAYER_INDEX).collect();
    let mut alpha_sum = vec![0f32; n];
    let mut top1 = vec![f32::MIN; n];
    let mut top2 = vec![f32::MIN; n];
    for &k in &counted {
        for (i, &a) in scaled[k].alpha().iter().enumerate() {
            alpha_sum[i] += a;
            if a > top1[i] {
                top2[i] = top1[i];
                top1[i] = a;
            } else if a > top2[i] {
                top2[i] = a;
            }
        }
    }
    let mut refined = Vec::with_capacity(TAG_COUNT);
    for (k, layer) in scaled.iter().enumerate() {
        if layer.max_alpha() < EMPTY_ALPHA {
            refined.push(layer.clone());
            continue;
        }
        let others_max: Vec<f32> = if k == HEAD_LAYER_INDEX {
            top1.clone()
        } else {
            (0..n).map(|i| if is_close(top1[i], layer.alpha()[i]) { top2[i] } else { top1[i] }).collect()
        };
        refined.push(refine_layer(refiner, &RefinerInputs { source, coarse: layer, others_max: &others_max, alpha_sum: &alpha_sum })?);
    }
    Ok(refined)
}

fn take_visible_colour_from_source(layers: &mut [Planes], source: &[f32]) {
    let n = layers[0].width * layers[0].height;
    let source_alpha: Vec<f32> = source[3 * n..].iter().map(|a| ((a - 0.3) / 0.4).clamp(0.0, 1.0)).collect();
    let mut transmission = vec![1f32; n];
    let mut weights: Vec<Option<Vec<f32>>> = vec![None; TAG_COUNT];
    for tag in DRAW_ORDER.iter().rev() {
        let Some(k) = tag_index(tag).filter(|&k| k != HEAD_LAYER_INDEX) else { continue };
        let reach: Vec<f32> = transmission.iter().zip(&source_alpha).map(|(t, s)| t * s).collect();
        if *tag == "face" {
            weights[HEAD_LAYER_INDEX] = Some(reach.clone());
        }
        for (t, a) in transmission.iter_mut().zip(layers[k].alpha()) {
            *t *= 1.0 - a;
        }
        weights[k] = Some(reach);
    }
    for (layer, weight) in layers.iter_mut().zip(weights) {
        let weight = weight.unwrap_or_else(|| vec![0.0; n]);
        for c in 0..3 {
            let plane = layer.plane_mut(c);
            for i in 0..n {
                plane[i] = weight[i] * source[c * n + i] + (1.0 - weight[i]) * plane[i];
            }
        }
    }
}

fn to_rgba8(layer: &Planes) -> Rgba {
    let n = layer.width * layer.height;
    let mut out = Rgba::new(layer.width, layer.height);
    for i in 0..n {
        for c in 0..4 {
            out.pixels[i * 4 + c] = (layer.data[c * n + i] * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        }
    }
    out
}

pub struct SplitModels {
    body: Session,
    head: Session,
    refiner: Session,
}

pub struct SplitFiles {
    pub body: PathBuf,
    pub head: PathBuf,
    pub refiner: PathBuf,
}

pub fn find_models(folder: &Path) -> Result<SplitFiles, Error> {
    Ok(SplitFiles {
        body: find_model_file(folder, "body")?,
        head: find_model_file(folder, "head")?,
        refiner: find_model_file(folder, "refiner")?,
    })
}

impl SplitModels {
    pub fn load(folder: &Path) -> Result<SplitModels, Error> {
        let files = find_models(folder)?;
        let threads = default_threads();
        Ok(SplitModels {
            body: load_checked_model(&files.body, &BODY, threads)?,
            head: load_checked_model(&files.head, &HEAD, threads)?,
            refiner: load_checked_model(&files.refiner, &REFINER, threads)?,
        })
    }
}

pub struct Split {
    pub canvas: Rgba,
    pub layers: Vec<(String, Rgba)>,
}

pub fn split_picture(models: &mut SplitModels, picture: &Rgba) -> Result<Split, Error> {
    let cut;
    let picture = if is_opaque(picture) {
        cut = remove_plain_background(picture)?;
        &cut
    } else {
        picture
    };
    let canvas = model_canvas(picture)?;
    let source = chw_from_rgba(&canvas);
    let coarse = coarse_layers(&canvas, &mut models.body, &mut models.head)?;
    let mut fine = refined_layers(&mut models.refiner, &source, &coarse)?;
    take_visible_colour_from_source(&mut fine, &source);
    let layers = DRAW_ORDER
        .iter()
        .filter_map(|tag| {
            let image = to_rgba8(&fine[tag_index(tag)?]);
            let solid = (0..image.pixel_count()).filter(|&i| image.alpha(i) > SOLID_ALPHA).count();
            (solid >= MIN_LAYER_PIXELS).then(|| (tag.to_string(), image))
        })
        .collect();
    Ok(Split { canvas, layers })
}
