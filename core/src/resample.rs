#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Box,
    Bilinear,
    Lanczos,
}

const PRECISION_BITS: u32 = 32 - 8 - 2;

impl Filter {
    fn support(self) -> f64 {
        match self {
            Filter::Box => 0.5,
            Filter::Bilinear => 1.0,
            Filter::Lanczos => 3.0,
        }
    }

    fn weight(self, x: f64) -> f64 {
        match self {
            Filter::Box => {
                if x > -0.5 && x <= 0.5 { 1.0 } else { 0.0 }
            }
            Filter::Bilinear => {
                let x = x.abs();
                if x < 1.0 { 1.0 - x } else { 0.0 }
            }
            Filter::Lanczos => {
                if x > -3.0 && x < 3.0 { sinc(x) * sinc(x / 3.0) } else { 0.0 }
            }
        }
    }
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else {
        let px = x * std::f64::consts::PI;
        px.sin() / px
    }
}

struct Taps {
    first: usize,
    weights: Vec<f64>,
}

fn taps_for_axis(input_len: usize, output_len: usize, filter: Filter) -> Vec<Taps> {
    let scale = input_len as f64 / output_len as f64;
    let filter_scale = scale.max(1.0);
    let support = filter.support() * filter_scale;
    (0..output_len)
        .map(|out| {
            let center = (out as f64 + 0.5) * scale;
            let first = ((center - support + 0.5) as i64).max(0) as usize;
            let end = ((center + support + 0.5) as i64).min(input_len as i64).max(first as i64) as usize;
            let mut weights: Vec<f64> = (first..end)
                .map(|x| filter.weight((x as f64 - center + 0.5) / filter_scale))
                .collect();
            let total: f64 = weights.iter().sum();
            if total != 0.0 {
                weights.iter_mut().for_each(|w| *w /= total);
            }
            Taps { first, weights }
        })
        .collect()
}

fn fixed_point(taps: &[Taps]) -> Vec<Vec<i32>> {
    let one = (1u64 << PRECISION_BITS) as f64;
    taps.iter()
        .map(|t| {
            t.weights
                .iter()
                .map(|&w| (w * one + if w < 0.0 { -0.5 } else { 0.5 }) as i32)
                .collect()
        })
        .collect()
}

fn clip8(sum: i64) -> u8 {
    if sum >= (1i64 << PRECISION_BITS << 8) {
        255
    } else if sum <= 0 {
        0
    } else {
        (sum >> PRECISION_BITS) as u8
    }
}

fn horizontal_pass_u8(src: &[u8], channels: usize, (width, height): (usize, usize), new_width: usize, filter: Filter) -> Vec<u8> {
    let rounding = 1i64 << (PRECISION_BITS - 1);
    let taps = taps_for_axis(width, new_width, filter);
    let weights = fixed_point(&taps);
    let mut out = vec![0u8; new_width * height * channels];
    for y in 0..height {
        for (x, (t, w)) in taps.iter().zip(&weights).enumerate() {
            for c in 0..channels {
                let mut sum = rounding;
                for (k, &wk) in w.iter().enumerate() {
                    sum += i64::from(src[(y * width + t.first + k) * channels + c]) * i64::from(wk);
                }
                out[(y * new_width + x) * channels + c] = clip8(sum);
            }
        }
    }
    out
}

fn vertical_pass_u8(src: &[u8], channels: usize, (width, height): (usize, usize), new_height: usize, filter: Filter) -> Vec<u8> {
    let rounding = 1i64 << (PRECISION_BITS - 1);
    let taps = taps_for_axis(height, new_height, filter);
    let weights = fixed_point(&taps);
    let mut out = vec![0u8; width * new_height * channels];
    for (y, (t, w)) in taps.iter().zip(&weights).enumerate() {
        for x in 0..width {
            for c in 0..channels {
                let mut sum = rounding;
                for (k, &wk) in w.iter().enumerate() {
                    sum += i64::from(src[((t.first + k) * width + x) * channels + c]) * i64::from(wk);
                }
                out[(y * width + x) * channels + c] = clip8(sum);
            }
        }
    }
    out
}

fn vertical_pass_first((width, height): (usize, usize), (new_width, new_height): (usize, usize)) -> bool {
    let shrink_y = height as i64 - new_height as i64;
    let shrink_x = width as i64 - new_width as i64;
    shrink_y > 0 && shrink_y > shrink_x * 2
}

fn resample_u8_channels(
    src: &[u8],
    channels: usize,
    size: (usize, usize),
    new_size: (usize, usize),
    filter: Filter,
) -> Vec<u8> {
    let ((width, height), (new_width, new_height)) = (size, new_size);
    if vertical_pass_first(size, new_size) {
        let vertical = vertical_pass_u8(src, channels, size, new_height, filter);
        if new_width == width {
            return vertical;
        }
        return horizontal_pass_u8(&vertical, channels, (width, new_height), new_width, filter);
    }
    let horizontal = if new_width != width {
        horizontal_pass_u8(src, channels, size, new_width, filter)
    } else {
        src.to_vec()
    };
    if new_height == height {
        return horizontal;
    }
    vertical_pass_u8(&horizontal, channels, (new_width, height), new_height, filter)
}

fn multiply_div_255(a: u8, b: u8) -> u8 {
    let t = u32::from(a) * u32::from(b) + 128;
    (((t >> 8) + t) >> 8) as u8
}

fn premultiply(rgba: &[u8]) -> Vec<u8> {
    let mut out = rgba.to_vec();
    for p in out.as_chunks_mut::<4>().0 {
        let alpha = p[3];
        if alpha != 255 {
            for c in &mut p[..3] {
                *c = multiply_div_255(*c, alpha);
            }
        }
    }
    out
}

fn unpremultiply(rgba: &mut [u8]) {
    for p in rgba.as_chunks_mut::<4>().0 {
        let alpha = u32::from(p[3]);
        if alpha != 255 && alpha != 0 {
            for c in &mut p[..3] {
                *c = ((255 * u32::from(*c)) / alpha).min(255) as u8;
            }
        }
    }
}

pub fn resize_rgba8(src: &[u8], size: (usize, usize), new_size: (usize, usize), filter: Filter) -> Vec<u8> {
    if size == new_size {
        return src.to_vec();
    }
    let mut out = resample_u8_channels(&premultiply(src), 4, size, new_size, filter);
    unpremultiply(&mut out);
    out
}

fn horizontal_pass_f32(src: &[f32], (width, height): (usize, usize), new_width: usize, filter: Filter) -> Vec<f32> {
    let taps = taps_for_axis(width, new_width, filter);
    let mut out = vec![0f32; new_width * height];
    for y in 0..height {
        for (x, t) in taps.iter().enumerate() {
            let row = &src[y * width + t.first..];
            let sum: f64 = t.weights.iter().zip(row).map(|(w, &v)| w * f64::from(v)).sum();
            out[y * new_width + x] = sum as f32;
        }
    }
    out
}

fn vertical_pass_f32(src: &[f32], (width, height): (usize, usize), new_height: usize, filter: Filter) -> Vec<f32> {
    let taps = taps_for_axis(height, new_height, filter);
    let mut out = vec![0f32; width * new_height];
    for (y, t) in taps.iter().enumerate() {
        for x in 0..width {
            let sum: f64 = t
                .weights
                .iter()
                .enumerate()
                .map(|(k, w)| w * f64::from(src[(t.first + k) * width + x]))
                .sum();
            out[y * width + x] = sum as f32;
        }
    }
    out
}

pub fn resize_f32(src: &[f32], size: (usize, usize), new_size: (usize, usize), filter: Filter) -> Vec<f32> {
    let ((width, height), (new_width, new_height)) = (size, new_size);
    if size == new_size {
        return src.to_vec();
    }
    if vertical_pass_first(size, new_size) {
        let vertical = vertical_pass_f32(src, size, new_height, filter);
        if new_width == width {
            return vertical;
        }
        return horizontal_pass_f32(&vertical, (width, new_height), new_width, filter);
    }
    let horizontal = if new_width != width { horizontal_pass_f32(src, size, new_width, filter) } else { src.to_vec() };
    if new_height == height {
        return horizontal;
    }
    vertical_pass_f32(&horizontal, (new_width, height), new_height, filter)
}
