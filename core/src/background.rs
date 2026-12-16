use crate::onnx::Error;
use crate::picture::Rgba;

const PLAIN_BORDER_SHARE: f64 = 0.9;
const BORDER_MATCH_DISTANCE: f64 = 30.0;
const CLEAR_DISTANCE: f64 = 24.0;
const EDGE_DISTANCE: f64 = 48.0;

pub fn is_opaque(picture: &Rgba) -> bool {
    (0..picture.pixel_count()).all(|i| picture.alpha(i) == u8::MAX)
}

fn rgb(picture: &Rgba, i: usize) -> [f64; 3] {
    [0, 1, 2].map(|c| f64::from(picture.pixels[i * 4 + c]))
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|c| (a[c] - b[c]).powi(2)).sum::<f64>().sqrt()
}

fn border_pixels(picture: &Rgba) -> Vec<usize> {
    let (w, h) = picture.size();
    (0..w * h).filter(|&i| i % w == 0 || i % w == w - 1 || i / w == 0 || i / w == h - 1).collect()
}

fn median_colour(picture: &Rgba, pixels: &[usize]) -> [f64; 3] {
    [0, 1, 2].map(|c| {
        let mut values: Vec<u8> = pixels.iter().map(|&i| picture.pixels[i * 4 + c]).collect();
        values.sort_unstable();
        f64::from(values[values.len() / 2])
    })
}

pub fn remove_plain_background(picture: &Rgba) -> Result<Rgba, Error> {
    let border = border_pixels(picture);
    let backdrop = median_colour(picture, &border);
    let matching = border.iter().filter(|&&i| distance(rgb(picture, i), backdrop) < BORDER_MATCH_DISTANCE).count();
    if (matching as f64) < PLAIN_BORDER_SHARE * border.len() as f64 {
        return Err("Settei needs a picture with a transparent or plain one-colour background. \
                    Cut the character out first and save it as a PNG."
            .into());
    }
    let (w, h) = picture.size();
    let near = |i: usize| distance(rgb(picture, i), backdrop);
    let mut reached = vec![false; w * h];
    let mut stack: Vec<usize> = border.into_iter().filter(|&i| near(i) < EDGE_DISTANCE).collect();
    for &i in &stack {
        reached[i] = true;
    }
    while let Some(i) = stack.pop() {
        if near(i) >= CLEAR_DISTANCE {
            continue;
        }
        let (x, y) = (i % w, i / w);
        let neighbours = [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)];
        for n in neighbours.into_iter().flatten() {
            if !reached[n] && near(n) < EDGE_DISTANCE {
                reached[n] = true;
                stack.push(n);
            }
        }
    }
    let mut out = picture.clone();
    for (i, &is_background) in reached.iter().enumerate() {
        if is_background {
            let share = ((near(i) - CLEAR_DISTANCE) / (EDGE_DISTANCE - CLEAR_DISTANCE)).clamp(0.0, 1.0);
            out.pixels[i * 4 + 3] = (share * 255.0).round() as u8;
        }
    }
    Ok(out)
}
