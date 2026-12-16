use std::path::Path;

use image::{DynamicImage, ImageDecoder, ImageReader, RgbaImage};

use crate::onnx::Error;

pub const MAX_PICTURE_PIXELS: u64 = 20_000_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Rgba {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

impl Rgba {
    pub fn new(width: usize, height: usize) -> Rgba {
        Rgba { width, height, pixels: vec![0; width * height * 4] }
    }

    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    pub fn alpha(&self, pixel_index: usize) -> u8 {
        self.pixels[pixel_index * 4 + 3]
    }

    pub fn pixel_count(&self) -> usize {
        self.width * self.height
    }

    pub fn crop(&self, x0: usize, y0: usize, x1: usize, y1: usize) -> Rgba {
        let mut out = Rgba::new(x1 - x0, y1 - y0);
        for y in y0..y1 {
            let from = (y * self.width + x0) * 4;
            let to = ((y - y0) * out.width) * 4;
            out.pixels[to..to + out.width * 4].copy_from_slice(&self.pixels[from..from + out.width * 4]);
        }
        out
    }

    pub fn paste(&mut self, other: &Rgba, x0: usize, y0: usize) {
        for y in 0..other.height {
            let to = ((y + y0) * self.width + x0) * 4;
            let from = y * other.width * 4;
            self.pixels[to..to + other.width * 4].copy_from_slice(&other.pixels[from..from + other.width * 4]);
        }
    }
}

pub fn load_picture(path: &Path) -> Result<Rgba, Error> {
    let mut decoder = ImageReader::open(path)?.with_guessed_format()?.into_decoder()?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PICTURE_PIXELS {
        return Err("pick a still picture of at most 20 million pixels".into());
    }
    let orientation = decoder.orientation()?;
    let mut picture = DynamicImage::from_decoder(decoder)?;
    picture.apply_orientation(orientation);
    let rgba = picture.to_rgba8();
    Ok(Rgba { width: rgba.width() as usize, height: rgba.height() as usize, pixels: rgba.into_raw() })
}

pub fn save_png(path: &Path, picture: &Rgba) -> Result<(), Error> {
    let image = RgbaImage::from_raw(picture.width as u32, picture.height as u32, picture.pixels.clone())
        .ok_or("picture buffer does not match its size")?;
    image.save(path)?;
    Ok(())
}

pub fn save_gray_png(path: &Path, width: usize, height: usize, values: Vec<u8>) -> Result<(), Error> {
    let image = image::GrayImage::from_raw(width as u32, height as u32, values).ok_or("gray buffer does not match its size")?;
    image.save(path)?;
    Ok(())
}
