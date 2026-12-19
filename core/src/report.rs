use std::fmt::Write as _;
use std::path::Path;

use serde::Serialize;

use crate::cleanup::{Layer, SOLID_ALPHA, painted, solid};
use crate::mask::{Connectivity, Mask};
use crate::onnx::Error;
use crate::picture::{Rgba, save_png};
use crate::resample::{Filter, resize_rgba8};

const SPECK_MAX_PIXELS: usize = 60;
const SPECK_MAX_SHARE: f64 = 0.1;
const COPY_MIN_PIXELS: usize = 200;
const COPY_MAX_MEAN_DIFFERENCE: f64 = 10.0;
const WRONG_COLOUR_DIFFERENCE: f32 = 30.0;
const TILE_WIDTH: usize = 160;
const CHECKER_CELL: usize = 8;
const HIDDEN_TINT: [f32; 3] = [0.0, 90.0, 255.0];
const HIDDEN_TINT_SHARE: f32 = 0.4;

#[derive(Serialize, Clone, Debug)]
pub struct LayerReport {
    pub name: String,
    pub px: usize,
    pub visible_px: usize,
    pub hidden_px: usize,
    pub specks: usize,
    pub copies: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct Report {
    pub layers: usize,
    pub holes_px: usize,
    pub wrong_px: usize,
    pub per_layer: Vec<LayerReport>,
}

pub struct ReportMaps {
    hidden: Vec<Mask>,
    holes: Mask,
    wrong: Mask,
}

fn speck_count(image: &Rgba) -> usize {
    let paint = painted(image);
    let (_, sizes) = paint.components(Connectivity::SidesAndCorners);
    if sizes.len() < 3 {
        return 0;
    }
    let total = paint.count() as f64;
    sizes[1..].iter().filter(|&&size| size < SPECK_MAX_PIXELS && (size as f64) < SPECK_MAX_SHARE * total).count()
}

fn copies_of(index: usize, layers: &[Layer], masks: &[Mask]) -> Vec<String> {
    let (_, image) = &layers[index];
    let mut copies = Vec::new();
    for j in index + 1..layers.len() {
        let both = masks[index].and(&masks[j]);
        let count = both.count();
        if count <= COPY_MIN_PIXELS {
            continue;
        }
        let front = &layers[j].1;
        let total: i64 = (0..image.pixel_count())
            .filter(|&i| both.get(i))
            .map(|i| (0..3).map(|c| (i64::from(image.pixels[i * 4 + c]) - i64::from(front.pixels[i * 4 + c])).abs()).sum::<i64>())
            .sum();
        if (total as f64 / (count * 3) as f64) < COPY_MAX_MEAN_DIFFERENCE {
            copies.push(format!("{} ({count} px)", layers[j].0));
        }
    }
    copies
}

fn composite(layers: &[Layer], pixel_count: usize) -> Vec<[f32; 3]> {
    let mut out = vec![[0f32; 3]; pixel_count];
    for (_, image) in layers {
        for (i, pixel) in image.pixels.as_chunks::<4>().0.iter().enumerate() {
            let alpha = f32::from(pixel[3]) / 255.0;
            for c in 0..3 {
                out[i][c] = f32::from(pixel[c]) * alpha + out[i][c] * (1.0 - alpha);
            }
        }
    }
    out
}

pub fn measure(source: &Rgba, layers: &[Layer]) -> (Report, ReportMaps) {
    let translucent = vec![false; layers.len()];
    measure_with_translucent(source, layers, &translucent)
}

pub fn measure_with_translucent(source: &Rgba, layers: &[Layer], translucent: &[bool]) -> (Report, ReportMaps) {
    let (width, height) = source.size();
    let solid_masks: Vec<Mask> = layers.iter().map(|(_, image)| solid(image)).collect();
    let layer_masks: Vec<Mask> = layers
        .iter()
        .enumerate()
        .map(|(index, (_, image))| if translucent[index] { painted(image) } else { solid_masks[index].clone() })
        .collect();
    let mut front = Mask::new(width, height);
    let mut covered = Mask::new(width, height);
    let mut per_layer = Vec::with_capacity(layers.len());
    let mut hidden = vec![Mask::new(width, height); layers.len()];
    for index in (0..layers.len()).rev() {
        let mine = &layer_masks[index];
        hidden[index] = mine.and(&front);
        let copies = if translucent[index] { Vec::new() } else { copies_of(index, layers, &solid_masks) };
        per_layer.push(LayerReport {
            name: layers[index].0.clone(),
            px: mine.count(),
            visible_px: mine.and_not(&front).count(),
            hidden_px: hidden[index].count(),
            specks: speck_count(&layers[index].1),
            copies,
        });
        covered = covered.or(mine);
        if !translucent[index] {
            front = front.or(&solid_masks[index]);
        }
    }
    per_layer.reverse();
    let mixed = composite(layers, width * height);
    let visible = Mask::from_fn(width, height, |i| source.alpha(i) > SOLID_ALPHA);
    let holes = visible.and_not(&covered);
    let wrong = Mask::from_fn(width, height, |i| {
        let difference: f32 = (0..3).map(|c| (mixed[i][c] - f32::from(source.pixels[i * 4 + c])).abs()).sum::<f32>() / 3.0;
        visible.get(i) && difference > WRONG_COLOUR_DIFFERENCE && !holes.get(i)
    });
    let report = Report { layers: layers.len(), holes_px: holes.count(), wrong_px: wrong.count(), per_layer };
    (report, ReportMaps { hidden, holes, wrong })
}

fn checker(x: usize, y: usize) -> f32 {
    if (x / CHECKER_CELL + y / CHECKER_CELL) % 2 == 1 { 230.0 } else { 200.0 }
}

fn problems_tile(source: &Rgba, maps: &ReportMaps) -> Rgba {
    let mut tile = Rgba::new(source.width, source.height);
    for i in 0..source.pixel_count() {
        let rgb = if maps.wrong.get(i) {
            [255, 0, 255]
        } else if maps.holes.get(i) {
            [255, 0, 0]
        } else {
            [0, 1, 2].map(|c| (f32::from(source.pixels[i * 4 + c]) * 0.5 + 127.0) as u8)
        };
        tile.pixels[i * 4..i * 4 + 3].copy_from_slice(&rgb);
        tile.pixels[i * 4 + 3] = 255;
    }
    tile
}

fn layer_tile(image: &Rgba, hidden: &Mask) -> Rgba {
    let mut tile = Rgba::new(image.width, image.height);
    for i in 0..image.pixel_count() {
        let (x, y) = (i % image.width, i / image.width);
        let alpha = f32::from(image.alpha(i)) / 255.0;
        for (c, tint) in HIDDEN_TINT.iter().enumerate() {
            let mut v = f32::from(image.pixels[i * 4 + c]) * alpha + checker(x, y) * (1.0 - alpha);
            if hidden.get(i) {
                v = v * (1.0 - HIDDEN_TINT_SHARE) + tint * HIDDEN_TINT_SHARE;
            }
            tile.pixels[i * 4 + c] = v.clamp(0.0, 255.0) as u8;
        }
        tile.pixels[i * 4 + 3] = 255;
    }
    tile
}

fn thumbnail(tile: &Rgba) -> Rgba {
    let height = tile.height * TILE_WIDTH / tile.width;
    Rgba { width: TILE_WIDTH, height, pixels: resize_rgba8(&tile.pixels, tile.size(), (TILE_WIDTH, height), Filter::Bilinear) }
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub fn write_report_page(folder: &Path, source: &Rgba, layers: &[Layer], report: &Report, maps: &ReportMaps) -> Result<(), Error> {
    let tiles = folder.join("tiles");
    std::fs::create_dir_all(&tiles)?;
    save_png(&tiles.join("problems.png"), &thumbnail(&problems_tile(source, maps)))?;
    let mut cards = String::new();
    for (index, ((name, image), stats)) in layers.iter().zip(&report.per_layer).enumerate() {
        save_png(&tiles.join(format!("{index:02}.png")), &thumbnail(&layer_tile(image, &maps.hidden[index])))?;
        let copies = if stats.copies.is_empty() { String::new() } else { format!("<br>copies {}", escape_html(&stats.copies.join(", "))) };
        let _ = writeln!(
            cards,
            "<figure><img src=\"tiles/{index:02}.png\"><figcaption><b>{}</b><br>{} px, {} hidden, {} specks{copies}</figcaption></figure>",
            escape_html(name),
            stats.px,
            stats.hidden_px,
            stats.specks
        );
    }
    let page = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>Settei export report</title>\n\
         <style>body{{font:13px system-ui;margin:20px;background:#fafaf8}}main{{display:flex;flex-wrap:wrap;gap:12px}}\
         figure{{margin:0;width:{TILE_WIDTH}px}}img{{width:{TILE_WIDTH}px;display:block}}figcaption{{margin-top:4px}}</style>\n\
         <h1>Export report</h1><p>{} layers. {} visible pixels no layer paints (red), {} pixels with the wrong colour (magenta). \
         Blue tint marks paint hidden behind layers in front.</p>\n\
         <main><figure><img src=\"tiles/problems.png\"><figcaption><b>problems</b></figcaption></figure>\n{cards}</main>\n",
        report.layers, report.holes_px, report.wrong_px
    );
    std::fs::write(folder.join("index.html"), page)?;
    std::fs::write(folder.join("report.json"), serde_json::to_string_pretty(report)?)?;
    Ok(())
}
