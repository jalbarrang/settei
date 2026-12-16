use std::cmp::Reverse;
use std::collections::BinaryHeap;

const KNOWN: u8 = 0;
const BAND: u8 = 1;
const INSIDE: u8 = 2;
const CHANGE: u8 = 3;
const FAR_TIME: f32 = 1.0e6;
const TINY: f32 = 1.0e-20;
const FLAT_DIRECTION: f32 = 0.000001;
const OPENCV_ROUNDING_BIAS: f64 = 0.5;

struct MarchQueue {
    heap: BinaryHeap<Reverse<(u64, usize)>>,
    next_order: u32,
}

impl MarchQueue {
    fn new() -> MarchQueue {
        MarchQueue { heap: BinaryHeap::new(), next_order: 0 }
    }

    fn push(&mut self, cell: usize, time: f32) {
        let mut bits = time.to_bits();
        if bits << 1 == 0 {
            bits = 0;
        }
        bits = if bits & 0x8000_0000 != 0 { !bits } else { bits | 0x8000_0000 };
        let key = ((bits as u64) << 32) | self.next_order as u64;
        self.next_order += 1;
        self.heap.push(Reverse((key, cell)));
    }

    fn pop(&mut self) -> Option<usize> {
        self.heap.pop().map(|Reverse((_, cell))| cell)
    }

    fn push_all_nonzero(&mut self, flags: &[u8]) {
        for (cell, &flag) in flags.iter().enumerate() {
            if flag != 0 {
                self.push(cell, 0.0);
            }
        }
    }
}

struct Grid {
    columns: usize,
    rows: usize,
}

impl Grid {
    fn at(&self, i: usize, j: usize) -> usize {
        i * self.columns + j
    }

    fn neighbours(&self, cell: usize) -> [(usize, usize); 4] {
        let (i, j) = (cell / self.columns, cell % self.columns);
        [(i.wrapping_sub(1), j), (i, j.wrapping_sub(1)), (i + 1, j), (i, j + 1)]
    }

    fn clear_border(&self, flags: &mut [u8]) {
        for j in 0..self.columns {
            flags[self.at(0, j)] = 0;
            flags[self.at(self.rows - 1, j)] = 0;
        }
        for i in 0..self.rows {
            flags[self.at(i, 0)] = 0;
            flags[self.at(i, self.columns - 1)] = 0;
        }
    }
}

fn solve_pair(a11: f64, a22: f64, known11: bool, known22: bool) -> f32 {
    let solution = match (known11, known22) {
        (true, true) => {
            let diff = a11 - a22;
            if diff.abs() >= 1.0 { 1.0 + a11.min(a22) } else { (a11 + a22 + (-diff).mul_add(diff, 2.0).sqrt()) * 0.5 }
        }
        (true, false) => 1.0 + a11,
        (false, true) => 1.0 + a22,
        (false, false) => 1.0 + a11.min(a22),
    };
    solution as f32
}

fn arrival_time(grid: &Grid, flags: &[u8], times: &[f32], i: usize, j: usize) -> f32 {
    let time = |i: usize, j: usize| times[grid.at(i, j)] as f64;
    let known = |i: usize, j: usize| flags[grid.at(i, j)] != INSIDE;
    let (up, down, left, right) = ((i - 1, j), (i + 1, j), (i, j - 1), (i, j + 1));
    [
        solve_pair(time(up.0, up.1), time(left.0, left.1), known(up.0, up.1), known(left.0, left.1)),
        solve_pair(time(down.0, down.1), time(left.0, left.1), known(down.0, down.1), known(left.0, left.1)),
        solve_pair(time(up.0, up.1), time(right.0, right.1), known(up.0, up.1), known(right.0, right.1)),
        solve_pair(time(down.0, down.1), time(right.0, right.1), known(down.0, down.1), known(right.0, right.1)),
    ]
    .into_iter()
    .fold(f32::MAX, f32::min)
}

fn march_outside(grid: &Grid, flags: &mut [u8], times: &mut [f32], queue: &mut MarchQueue) {
    while let Some(cell) = queue.pop() {
        flags[cell] = CHANGE;
        for (i, j) in grid.neighbours(cell) {
            if i == 0 || j == 0 || i == usize::MAX || j == usize::MAX || i > grid.rows || j > grid.columns {
                continue;
            }
            let neighbour = grid.at(i, j);
            if flags[neighbour] == INSIDE {
                let time = arrival_time(grid, flags, times, i, j);
                times[neighbour] = time;
                flags[neighbour] = BAND;
                queue.push(neighbour, time);
            }
        }
    }
    for (flag, time) in flags.iter_mut().zip(times.iter_mut()) {
        if *flag == CHANGE {
            *flag = KNOWN;
            *time = -*time;
        }
    }
}

struct Disk {
    range: usize,
    half_widths: Vec<usize>,
    weights: Vec<f32>,
    direction_threshold: f32,
}

impl Disk {
    fn new(range: usize) -> Disk {
        let r = range as i64;
        let side = 2 * range + 1;
        let half_widths = (-r..=r)
            .map(|dk| {
                let mut half = 0i64;
                while (half + 1) * (half + 1) + dk * dk <= r * r {
                    half += 1;
                }
                half as usize
            })
            .collect();
        let mut weights = vec![0f32; side * side];
        for dk in -r..=r {
            for dl in -r..=r {
                if dk == 0 && dl == 0 {
                    continue;
                }
                let (ry, rx) = (-dk as f32, -dl as f32);
                let length = rx * rx + ry * ry;
                weights[((dk + r) as usize) * side + (dl + r) as usize] = (1.0 / (length as f64 * (length as f64).sqrt())) as f32;
            }
        }
        Disk { range, half_widths, weights, direction_threshold: direction_threshold() }
    }

    fn weight(&self, dk: i64, dl: i64) -> f32 {
        let side = 2 * self.range + 1;
        let r = self.range as i64;
        self.weights[((dk + r) as usize) * side + (dl + r) as usize]
    }
}

fn direction_threshold() -> f32 {
    let mut result = 0.01f32;
    while result as f64 > 0.01 {
        result = f32::from_bits(result.to_bits() - 1);
    }
    while f32::from_bits(result.to_bits() + 1) as f64 <= 0.01 {
        result = f32::from_bits(result.to_bits() + 1);
    }
    result
}

fn time_gradient(grid: &Grid, flags: &[u8], times: &[f32], i: usize, j: usize) -> (f32, f32) {
    let known = |i: usize, j: usize| flags[grid.at(i, j)] != INSIDE;
    let t = |i: usize, j: usize| times[grid.at(i, j)];
    let gx = match (known(i, j + 1), known(i, j - 1)) {
        (true, true) => (t(i, j + 1) - t(i, j - 1)) * 0.5,
        (true, false) => t(i, j + 1) - t(i, j),
        (false, true) => t(i, j) - t(i, j - 1),
        (false, false) => 0.0,
    };
    let gy = match (known(i + 1, j), known(i - 1, j)) {
        (true, true) => (t(i + 1, j) - t(i - 1, j)) * 0.5,
        (true, false) => t(i + 1, j) - t(i, j),
        (false, true) => t(i, j) - t(i - 1, j),
        (false, false) => 0.0,
    };
    (gx, gy)
}

struct Picture<'a> {
    rgb: &'a mut [u8],
    width: usize,
}

impl Picture<'_> {
    fn value(&self, row: usize, column: usize, channel: usize) -> f32 {
        self.rgb[(row * self.width + column) * 3 + channel] as f32
    }
}

fn paint_cell(grid: &Grid, flags: &[u8], times: &[f32], picture: &mut Picture, disk: &Disk, (i, j): (usize, usize)) {
    let gradient = time_gradient(grid, flags, times, i, j);
    let range = disk.range;
    let t_here = times[grid.at(i, j)];
    let k_begin = i.saturating_sub(range).max(1);
    let k_end = (i + range).min(grid.rows - 2);
    let mut intensity = [0f32; 3];
    let mut jx = [0f32; 3];
    let mut jy = [0f32; 3];
    let mut total = [TINY; 3];
    for k in k_begin..=k_end {
        let km = k - 1 + (k == 1) as usize;
        let kp = k - 1 - (k == grid.rows - 2) as usize;
        let half = disk.half_widths[k + range - i];
        let l_begin = j.saturating_sub(half).max(1);
        let l_end = (j + half).min(grid.columns - 2);
        if l_begin > l_end {
            continue;
        }
        let ry = i as f32 - k as f32;
        let ry_gy = ry * gradient.1;
        for l in l_begin..=l_end {
            if flags[grid.at(k, l)] == INSIDE {
                continue;
            }
            let rx = j as f32 - l as f32;
            let level = (1.0 / (1.0f32 + (times[grid.at(k, l)] - t_here).abs()) as f64) as f32;
            let mut direction = rx.mul_add(gradient.0, ry_gy);
            if direction.abs() <= disk.direction_threshold {
                direction = FLAT_DIRECTION;
            }
            let weight = (disk.weight(k as i64 - i as i64, l as i64 - j as i64) * level * direction).abs();
            let lm = l - 1 + (l == 1) as usize;
            let lp = l - 1 - (l == grid.columns - 2) as usize;
            let known = |a: usize, b: usize| flags[grid.at(a, b)] != INSIDE;
            for c in 0..3 {
                let gx = match (known(k, l + 1), known(k, l - 1)) {
                    (true, true) => (picture.value(km, lp + 1, c) - picture.value(km, lm - 1, c)) * 2.0,
                    (true, false) => picture.value(km, lp + 1, c) - picture.value(km, lm, c),
                    (false, true) => picture.value(km, lp, c) - picture.value(km, lm - 1, c),
                    (false, false) => 0.0,
                };
                let gy = match (known(k + 1, l), known(k - 1, l)) {
                    (true, true) => (picture.value(kp + 1, lm, c) - picture.value(km - 1, lm, c)) * 2.0,
                    (true, false) => picture.value(kp + 1, lm, c) - picture.value(km, lm, c),
                    (false, true) => picture.value(kp, lm, c) - picture.value(km - 1, lm, c),
                    (false, false) => 0.0,
                };
                intensity[c] = weight.mul_add(picture.value(k - 1, l - 1, c), intensity[c]);
                jx[c] = (-weight).mul_add(gx * rx, jx[c]);
                jy[c] = (-weight).mul_add(gy * ry, jy[c]);
                total[c] += weight;
            }
        }
    }
    for c in 0..3 {
        let value = intensity[c] / total[c] + (jx[c] + jy[c]) / (jx[c].mul_add(jx[c], jy[c] * jy[c]).sqrt() + TINY);
        picture.rgb[((i - 1) * picture.width + j - 1) * 3 + c] = (value as f64 + OPENCV_ROUNDING_BIAS).round_ties_even().clamp(0.0, 255.0) as u8;
    }
}

fn dilate(grid: &Grid, flags: &[u8], radius: usize, cross: bool) -> Vec<u8> {
    let mut out = vec![0u8; flags.len()];
    for i in 0..grid.rows {
        for j in 0..grid.columns {
            let mut best = 0u8;
            for di in -(radius as i64)..=radius as i64 {
                for dj in -(radius as i64)..=radius as i64 {
                    if cross && di != 0 && dj != 0 {
                        continue;
                    }
                    let (a, b) = (i as i64 + di, j as i64 + dj);
                    if a >= 0 && b >= 0 && (a as usize) < grid.rows && (b as usize) < grid.columns {
                        best = best.max(flags[grid.at(a as usize, b as usize)]);
                    }
                }
            }
            out[grid.at(i, j)] = best;
        }
    }
    out
}

pub fn inpaint_telea(rgb: &mut [u8], width: usize, height: usize, unknown: &[bool], radius: usize) {
    if !unknown.iter().any(|&u| u) {
        return;
    }
    let range = radius.clamp(1, 100);
    let grid = Grid { columns: width + 2, rows: height + 2 };
    let mut mask = vec![KNOWN; grid.columns * grid.rows];
    for y in 0..height {
        for x in 0..width {
            if unknown[y * width + x] {
                mask[grid.at(y + 1, x + 1)] = INSIDE;
            }
        }
    }
    grid.clear_border(&mut mask);
    let mut band: Vec<u8> = dilate(&grid, &mask, 1, true).iter().zip(&mask).map(|(d, m)| d.saturating_sub(*m)).collect();
    grid.clear_border(&mut band);
    let mut times = vec![FAR_TIME; mask.len()];
    for (time, &b) in times.iter_mut().zip(&band) {
        if b != 0 {
            *time = 0.0;
        }
    }
    let mut outside: Vec<u8> = dilate(&grid, &mask, range, false)
        .iter()
        .zip(&mask)
        .zip(&band)
        .map(|((d, m), b)| d.saturating_sub(*m).saturating_sub(*b))
        .collect();
    let mut outside_queue = MarchQueue::new();
    outside_queue.push_all_nonzero(&band);
    grid.clear_border(&mut outside);
    march_outside(&grid, &mut outside, &mut times, &mut outside_queue);
    let mut queue = MarchQueue::new();
    queue.push_all_nonzero(&band);
    let disk = Disk::new(range);
    let mut picture = Picture { rgb, width };
    while let Some(cell) = queue.pop() {
        mask[cell] = KNOWN;
        for (i, j) in grid.neighbours(cell) {
            if i == 0 || j == 0 || i == usize::MAX || j == usize::MAX || i > grid.rows - 1 || j > grid.columns - 1 {
                continue;
            }
            let neighbour = grid.at(i, j);
            if mask[neighbour] == INSIDE {
                let time = arrival_time(&grid, &mask, &times, i, j);
                times[neighbour] = time;
                paint_cell(&grid, &mask, &times, &mut picture, &disk, (i, j));
                mask[neighbour] = BAND;
                queue.push(neighbour, time);
            }
        }
    }
}
