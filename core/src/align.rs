use crate::mask::Mask;

const COARSE_FACTOR: usize = 8;
const MIDDLE_FACTOR: usize = 2;
const COARSE_SAMPLES: usize = 400;
const FINE_SAMPLES: usize = 1_500;
const COARSE_SCALES: (f32, f32, f32) = (0.8, 1.25, 0.02);
const COARSE_ANGLES_DEGREES: [f32; 5] = [-4.0, -2.0, 0.0, 2.0, 4.0];
const COARSE_SHIFT_SHARE: f32 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Similarity {
    pub scale: f32,
    pub angle: f32,
    pub shift: [f32; 2],
    pub centre: [f32; 2],
}

impl Similarity {
    pub fn apply(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let (sin, cos) = self.angle.sin_cos();
        let (dx, dy) = (x - self.centre[0], y - self.centre[1]);
        [
            self.scale * (cos * dx - sin * dy) + self.centre[0] + self.shift[0],
            self.scale * (sin * dx + cos * dy) + self.centre[1] + self.shift[1],
        ]
    }

    fn scaled(&self, factor: f32) -> Similarity {
        Similarity {
            scale: self.scale,
            angle: self.angle,
            shift: [self.shift[0] * factor, self.shift[1] * factor],
            centre: [self.centre[0] * factor, self.centre[1] * factor],
        }
    }
}

pub struct Alignment {
    pub transform: Similarity,
    pub mean_error: f32,
}

#[derive(Clone)]
struct Grey {
    width: usize,
    height: usize,
    values: Vec<f32>,
}

impl Grey {
    fn from_rgb(rgb: &[u8], width: usize, height: usize) -> Grey {
        let values = rgb.as_chunks::<3>().0.iter().map(|p| 0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2])).collect();
        Grey { width, height, values }
    }

    fn shrink(&self, factor: usize) -> Grey {
        let (width, height) = ((self.width / factor).max(1), (self.height / factor).max(1));
        let mut values = vec![0f32; width * height];
        for y in 0..height {
            for x in 0..width {
                let mut total = 0f32;
                let mut count = 0f32;
                for sy in y * factor..((y + 1) * factor).min(self.height) {
                    for sx in x * factor..((x + 1) * factor).min(self.width) {
                        total += self.values[sy * self.width + sx];
                        count += 1.0;
                    }
                }
                values[y * width + x] = total / count.max(1.0);
            }
        }
        Grey { width, height, values }
    }

    fn sample(&self, [x, y]: [f32; 2]) -> f32 {
        let x = x.clamp(0.0, (self.width - 1) as f32);
        let y = y.clamp(0.0, (self.height - 1) as f32);
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.width - 1), (y0 + 1).min(self.height - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let at = |x: usize, y: usize| self.values[y * self.width + x];
        let top = at(x0, y0) * (1.0 - fx) + at(x1, y0) * fx;
        let bottom = at(x0, y1) * (1.0 - fx) + at(x1, y1) * fx;
        top * (1.0 - fy) + bottom * fy
    }
}

fn sample_points(mask: &Mask, factor: usize, limit: usize) -> Vec<[f32; 2]> {
    let points: Vec<[f32; 2]> = (0..mask.width * mask.height)
        .filter(|&i| mask.get(i))
        .map(|i| [((i % mask.width) / factor) as f32, ((i / mask.width) / factor) as f32])
        .collect();
    let step = (points.len() / limit).max(1);
    points.into_iter().step_by(step).collect()
}

fn mean_error(reference: &Grey, answer: &Grey, points: &[[f32; 2]], transform: &Similarity) -> f32 {
    let total: f32 = points.iter().map(|&p| (reference.sample(p) - answer.sample(transform.apply(p))).abs()).sum();
    total / points.len().max(1) as f32
}

fn refine(reference: &Grey, answer: &Grey, points: &[[f32; 2]], start: Similarity, shift_step: f32) -> (Similarity, f32) {
    let mut best = start;
    let mut best_error = mean_error(reference, answer, points, &best);
    let mut steps = (shift_step, 0.01f32, 0.5f32.to_radians());
    for _ in 0..6 {
        let mut improved = true;
        while improved {
            improved = false;
            let candidates = [
                Similarity { shift: [best.shift[0] + steps.0, best.shift[1]], ..best },
                Similarity { shift: [best.shift[0] - steps.0, best.shift[1]], ..best },
                Similarity { shift: [best.shift[0], best.shift[1] + steps.0], ..best },
                Similarity { shift: [best.shift[0], best.shift[1] - steps.0], ..best },
                Similarity { scale: best.scale + steps.1, ..best },
                Similarity { scale: best.scale - steps.1, ..best },
                Similarity { angle: best.angle + steps.2, ..best },
                Similarity { angle: best.angle - steps.2, ..best },
            ];
            for candidate in candidates {
                let error = mean_error(reference, answer, points, &candidate);
                if error < best_error {
                    best = candidate;
                    best_error = error;
                    improved = true;
                }
            }
        }
        steps = (steps.0 / 2.0, steps.1 / 2.0, steps.2 / 2.0);
    }
    (best, best_error)
}

pub fn align_answer(reference_rgb: &[u8], answer_rgb: &[u8], width: usize, height: usize, seen: &Mask) -> Option<Alignment> {
    if !seen.any() {
        return None;
    }
    let reference = Grey::from_rgb(reference_rgb, width, height);
    let answer = Grey::from_rgb(answer_rgb, width, height);
    let (small_reference, small_answer) = (reference.shrink(COARSE_FACTOR), answer.shrink(COARSE_FACTOR));
    let coarse_points = sample_points(seen, COARSE_FACTOR, COARSE_SAMPLES);
    let centre = [small_reference.width as f32 / 2.0, small_reference.height as f32 / 2.0];
    let reach_x = (small_reference.width as f32 * COARSE_SHIFT_SHARE) as i32;
    let reach_y = (small_reference.height as f32 * COARSE_SHIFT_SHARE) as i32;
    let mut best = (Similarity { scale: 1.0, angle: 0.0, shift: [0.0, 0.0], centre }, f32::MAX);
    let (low, high, step) = COARSE_SCALES;
    let scale_count = ((high - low) / step).round() as usize + 1;
    for scale in (0..scale_count).map(|k| low + k as f32 * step) {
        for angle in COARSE_ANGLES_DEGREES.map(f32::to_radians) {
            for dy in -reach_y..=reach_y {
                for dx in -reach_x..=reach_x {
                    let candidate = Similarity { scale, angle, shift: [dx as f32, dy as f32], centre };
                    let error = mean_error(&small_reference, &small_answer, &coarse_points, &candidate);
                    if error < best.1 {
                        best = (candidate, error);
                    }
                }
            }
        }
    }
    let (coarse, _) = refine(&small_reference, &small_answer, &coarse_points, best.0, 1.0);
    let (middle_reference, middle_answer) = (reference.shrink(MIDDLE_FACTOR), answer.shrink(MIDDLE_FACTOR));
    let middle_points = sample_points(seen, MIDDLE_FACTOR, FINE_SAMPLES);
    let to_middle = (COARSE_FACTOR / MIDDLE_FACTOR) as f32;
    let (middle, _) = refine(&middle_reference, &middle_answer, &middle_points, coarse.scaled(to_middle), to_middle / 2.0);
    let full_points = sample_points(seen, 1, FINE_SAMPLES);
    let (transform, mean_error) =
        refine(&reference, &answer, &full_points, middle.scaled(MIDDLE_FACTOR as f32), MIDDLE_FACTOR as f32 / 2.0);
    Some(Alignment { transform, mean_error })
}

pub fn warp_rgb(answer_rgb: &[u8], width: usize, height: usize, transform: &Similarity) -> Vec<u8> {
    let channels: Vec<Grey> = (0..3)
        .map(|c| Grey { width, height, values: answer_rgb.as_chunks::<3>().0.iter().map(|p| f32::from(p[c])).collect() })
        .collect();
    let mut out = vec![0u8; width * height * 3];
    for y in 0..height {
        for x in 0..width {
            let point = transform.apply([x as f32, y as f32]);
            for (c, channel) in channels.iter().enumerate() {
                out[(y * width + x) * 3 + c] = channel.sample(point).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}
