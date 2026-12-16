use std::path::{Path, PathBuf};

use ort::session::Session;
use ort::value::TensorRef;

use crate::cv_resize::{resize_linear_f32, resize_linear_u8};
use crate::onnx::{Error, Interface, default_threads, find_model_file, load_checked_model};

const ENCODER: Interface = Interface {
    model: "Segment Anything 2.1 encoder",
    inputs: &["image"],
    outputs: &["image_embed", "high_res_feats_0", "high_res_feats_1"],
};
const DECODER: Interface = Interface {
    model: "Segment Anything 2.1 decoder",
    inputs: &["image_embed", "high_res_feats_0", "high_res_feats_1", "point_coords", "point_labels", "mask_input", "has_mask_input"],
    outputs: &["masks", "iou_predictions"],
};
const INPUT_SIZE: usize = 1024;
const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const STD: [f32; 3] = [0.229, 0.224, 0.225];
const CONFIDENT_SCORE: f32 = 0.6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointLabel {
    OnObject,
    OffObject,
}

struct Features {
    image_embed: Vec<f32>,
    high_res_0: Vec<f32>,
    high_res_1: Vec<f32>,
}

pub struct Sam {
    encoder: Session,
    decoder: Session,
    features: Option<Features>,
    size: (usize, usize),
}

pub struct Guess {
    pub mask: Vec<bool>,
    pub score: f32,
    pub pixel_count: usize,
}

pub struct SamFiles {
    pub encoder: PathBuf,
    pub decoder: PathBuf,
}

pub fn find_models(folder: &Path) -> Result<SamFiles, Error> {
    Ok(SamFiles { encoder: find_model_file(folder, "encoder")?, decoder: find_model_file(folder, "decoder")? })
}

pub fn encoder_input(rgb: &[u8], size: (usize, usize)) -> Vec<f32> {
    let resized = resize_linear_u8(rgb, 3, size, (INPUT_SIZE, INPUT_SIZE));
    let plane = INPUT_SIZE * INPUT_SIZE;
    let mut input = vec![0f32; 3 * plane];
    for (i, pixel) in resized.as_chunks::<3>().0.iter().enumerate() {
        for c in 0..3 {
            input[c * plane + i] = (f32::from(pixel[c]) / 255.0 - MEAN[c]) / STD[c];
        }
    }
    input
}

impl Sam {
    pub fn load(folder: &Path) -> Result<Sam, Error> {
        let files = find_models(folder)?;
        let threads = default_threads();
        Ok(Sam {
            encoder: load_checked_model(&files.encoder, &ENCODER, threads)?,
            decoder: load_checked_model(&files.decoder, &DECODER, threads)?,
            features: None,
            size: (0, 0),
        })
    }

    pub fn set_image(&mut self, rgb: &[u8], size: (usize, usize)) -> Result<(), Error> {
        let input = encoder_input(rgb, size);
        let outputs = self
            .encoder
            .run(ort::inputs!["image" => TensorRef::from_array_view(([1usize, 3, INPUT_SIZE, INPUT_SIZE], &input[..]))?])?;
        let take = |name: &str| -> Result<Vec<f32>, Error> { Ok(outputs[name].try_extract_tensor::<f32>()?.1.to_vec()) };
        self.features = Some(Features {
            image_embed: take("image_embed")?,
            high_res_0: take("high_res_feats_0")?,
            high_res_1: take("high_res_feats_1")?,
        });
        self.size = size;
        Ok(())
    }

    pub fn has_image(&self) -> bool {
        self.features.is_some()
    }

    pub fn predict(&mut self, points: &[([f32; 2], PointLabel)], limit_pixels: Option<usize>) -> Result<Vec<Guess>, Error> {
        let features = self.features.as_ref().ok_or("no image set for Segment Anything")?;
        let (width, height) = self.size;
        let coords: Vec<f32> = points
            .iter()
            .flat_map(|([x, y], _)| [x * INPUT_SIZE as f32 / width as f32, y * INPUT_SIZE as f32 / height as f32])
            .collect();
        let labels: Vec<f32> = points
            .iter()
            .map(|(_, label)| if *label == PointLabel::OnObject { 1.0 } else { 0.0 })
            .collect();
        let empty_mask = vec![0f32; 256 * 256];
        let no_mask = [0f32];
        let outputs = self.decoder.run(ort::inputs![
            "image_embed" => TensorRef::from_array_view(([1usize, 256, 64, 64], &features.image_embed[..]))?,
            "high_res_feats_0" => TensorRef::from_array_view(([1usize, 32, 256, 256], &features.high_res_0[..]))?,
            "high_res_feats_1" => TensorRef::from_array_view(([1usize, 64, 128, 128], &features.high_res_1[..]))?,
            "point_coords" => TensorRef::from_array_view(([1usize, points.len(), 2], &coords[..]))?,
            "point_labels" => TensorRef::from_array_view(([1usize, points.len()], &labels[..]))?,
            "mask_input" => TensorRef::from_array_view(([1usize, 1, 256, 256], &empty_mask[..]))?,
            "has_mask_input" => TensorRef::from_array_view(([1usize], &no_mask[..]))?,
        ])?;
        let (mask_shape, masks) = outputs["masks"].try_extract_tensor::<f32>()?;
        let (_, scores) = outputs["iou_predictions"].try_extract_tensor::<f32>()?;
        let (mask_height, mask_width) = (mask_shape[2] as usize, mask_shape[3] as usize);
        let plane = mask_height * mask_width;
        let mut guesses: Vec<Guess> = scores
            .iter()
            .enumerate()
            .map(|(k, &score)| {
                let logits = &masks[k * plane..(k + 1) * plane];
                let logits = if (mask_width, mask_height) == (width, height) {
                    logits.to_vec()
                } else {
                    resize_linear_f32(logits, (mask_width, mask_height), (width, height))
                };
                let mask: Vec<bool> = logits.iter().map(|&v| v > 0.0).collect();
                let pixel_count = mask.iter().filter(|&&m| m).count();
                Guess { mask, score, pixel_count }
            })
            .collect();
        let limit = limit_pixels.unwrap_or(width * height);
        let rank = |g: &Guess| {
            let fits = g.pixel_count <= limit;
            (fits && g.score > CONFIDENT_SCORE, if fits { g.pixel_count as i64 } else { -(g.pixel_count as i64) })
        };
        guesses.sort_by_key(|g| std::cmp::Reverse(rank(g)));
        Ok(guesses)
    }
}
