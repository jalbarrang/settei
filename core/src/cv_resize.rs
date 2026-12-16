const COEFFICIENT_BITS: u32 = 11;
const COEFFICIENT_SCALE: f32 = (1 << COEFFICIENT_BITS) as f32;

struct LinearTap {
    first: usize,
    second: usize,
    weight: f32,
}

fn linear_taps(input_len: usize, output_len: usize) -> Vec<LinearTap> {
    let scale = 1.0 / (output_len as f64 / input_len as f64);
    (0..output_len)
        .map(|out| {
            let position = ((out as f64 + 0.5) * scale - 0.5) as f32;
            let mut first = position.floor() as i64;
            let mut weight = position - first as f32;
            if first < 0 {
                first = 0;
                weight = 0.0;
            }
            if first >= input_len as i64 - 1 {
                first = input_len as i64 - 1;
                weight = 0.0;
            }
            let first = first as usize;
            LinearTap { first, second: (first + 1).min(input_len - 1), weight }
        })
        .collect()
}

fn fixed_weights(tap: &LinearTap) -> (i32, i32) {
    let near = ((1.0 - tap.weight) * COEFFICIENT_SCALE).round() as i32;
    (near, (1 << COEFFICIENT_BITS) - near)
}

pub fn resize_linear_u8(
    src: &[u8],
    channels: usize,
    (width, height): (usize, usize),
    (new_width, new_height): (usize, usize),
) -> Vec<u8> {
    let columns = linear_taps(width, new_width);
    let rows = linear_taps(height, new_height);
    let column_weights: Vec<(i32, i32)> = columns.iter().map(fixed_weights).collect();
    let row_weights: Vec<(i32, i32)> = rows.iter().map(fixed_weights).collect();
    let horizontal_row = |y: usize| -> Vec<i32> {
        let line = &src[y * width * channels..(y + 1) * width * channels];
        let mut out = vec![0i32; new_width * channels];
        for (x, (tap, &(near, far))) in columns.iter().zip(&column_weights).enumerate() {
            for c in 0..channels {
                out[x * channels + c] =
                    i32::from(line[tap.first * channels + c]) * near + i32::from(line[tap.second * channels + c]) * far;
            }
        }
        out
    };
    let horizontal: Vec<Vec<i32>> = (0..height).map(horizontal_row).collect();
    let mut out = vec![0u8; new_width * new_height * channels];
    for (y, (tap, &(near, far))) in rows.iter().zip(&row_weights).enumerate() {
        let top = &horizontal[tap.first];
        let bottom = &horizontal[tap.second];
        for (i, value) in out[y * new_width * channels..(y + 1) * new_width * channels].iter_mut().enumerate() {
            let a = ((top[i] >> 4) * near) >> 16;
            let b = ((bottom[i] >> 4) * far) >> 16;
            *value = ((a + b + 2) >> 2).clamp(0, 255) as u8;
        }
    }
    out
}

pub fn resize_linear_f32(src: &[f32], (width, height): (usize, usize), (new_width, new_height): (usize, usize)) -> Vec<f32> {
    let columns = linear_taps(width, new_width);
    let rows = linear_taps(height, new_height);
    let horizontal: Vec<Vec<f32>> = (0..height)
        .map(|y| {
            let line = &src[y * width..(y + 1) * width];
            columns.iter().map(|t| line[t.first] * (1.0 - t.weight) + line[t.second] * t.weight).collect()
        })
        .collect();
    let mut out = vec![0f32; new_width * new_height];
    for (y, tap) in rows.iter().enumerate() {
        let (top, bottom) = (&horizontal[tap.first], &horizontal[tap.second]);
        for x in 0..new_width {
            out[y * new_width + x] = top[x] * (1.0 - tap.weight) + bottom[x] * tap.weight;
        }
    }
    out
}
