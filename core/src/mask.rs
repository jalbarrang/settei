#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mask {
    pub width: usize,
    pub height: usize,
    pub bits: Vec<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connectivity {
    Sides,
    SidesAndCorners,
}

pub struct NearestFeature {
    pub distance: Vec<f64>,
    pub index: Vec<usize>,
}

impl Mask {
    pub fn new(width: usize, height: usize) -> Mask {
        Mask { width, height, bits: vec![false; width * height] }
    }

    pub fn from_fn(width: usize, height: usize, f: impl Fn(usize) -> bool) -> Mask {
        Mask { width, height, bits: (0..width * height).map(f).collect() }
    }

    pub fn count(&self) -> usize {
        self.bits.iter().filter(|&&b| b).count()
    }

    pub fn any(&self) -> bool {
        self.bits.iter().any(|&b| b)
    }

    pub fn get(&self, i: usize) -> bool {
        self.bits[i]
    }

    pub fn set(&mut self, i: usize, value: bool) {
        self.bits[i] = value;
    }

    pub fn zip_with(&self, other: &Mask, f: impl Fn(bool, bool) -> bool) -> Mask {
        Mask { width: self.width, height: self.height, bits: self.bits.iter().zip(&other.bits).map(|(&a, &b)| f(a, b)).collect() }
    }

    pub fn and(&self, other: &Mask) -> Mask {
        self.zip_with(other, |a, b| a && b)
    }

    pub fn or(&self, other: &Mask) -> Mask {
        self.zip_with(other, |a, b| a || b)
    }

    pub fn and_not(&self, other: &Mask) -> Mask {
        self.zip_with(other, |a, b| a && !b)
    }

    pub fn not(&self) -> Mask {
        Mask { width: self.width, height: self.height, bits: self.bits.iter().map(|&b| !b).collect() }
    }

    fn cross_step(&self, grow: bool) -> Mask {
        let (w, h) = (self.width, self.height);
        let mut out = Mask::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let neighbours = [
                    (x > 0).then(|| self.bits[i - 1]),
                    (x + 1 < w).then(|| self.bits[i + 1]),
                    (y > 0).then(|| self.bits[i - w]),
                    (y + 1 < h).then(|| self.bits[i + w]),
                ];
                out.bits[i] = if grow {
                    self.bits[i] || neighbours.contains(&Some(true))
                } else {
                    self.bits[i] && neighbours.iter().all(|n| *n == Some(true))
                };
            }
        }
        out
    }

    pub fn dilate(&self, iterations: usize) -> Mask {
        (0..iterations).fold(self.clone(), |m, _| m.cross_step(true))
    }

    pub fn erode(&self, iterations: usize) -> Mask {
        (0..iterations).fold(self.clone(), |m, _| m.cross_step(false))
    }

    pub fn close(&self, iterations: usize) -> Mask {
        self.dilate(iterations).erode(iterations)
    }

    pub fn open(&self, iterations: usize) -> Mask {
        self.erode(iterations).dilate(iterations)
    }

    pub fn fill_holes(&self) -> Mask {
        let (w, h) = (self.width, self.height);
        let mut outside = vec![false; w * h];
        let mut stack: Vec<usize> = (0..w * h)
            .filter(|&i| {
                let (x, y) = (i % w, i / w);
                !self.bits[i] && (x == 0 || y == 0 || x == w - 1 || y == h - 1)
            })
            .collect();
        for &i in &stack {
            outside[i] = true;
        }
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            let neighbours = [
                (x > 0).then(|| i - 1),
                (x + 1 < w).then(|| i + 1),
                (y > 0).then(|| i - w),
                (y + 1 < h).then(|| i + w),
            ];
            for n in neighbours.into_iter().flatten() {
                if !self.bits[n] && !outside[n] {
                    outside[n] = true;
                    stack.push(n);
                }
            }
        }
        Mask { width: w, height: h, bits: outside.iter().map(|&o| !o).collect() }
    }

    pub fn components(&self, connectivity: Connectivity) -> (Vec<usize>, Vec<usize>) {
        let (w, h) = (self.width, self.height);
        let mut labels = vec![0usize; w * h];
        let mut sizes = vec![0usize];
        let mut stack = Vec::new();
        for start in 0..w * h {
            if !self.bits[start] || labels[start] != 0 {
                continue;
            }
            let label = sizes.len();
            sizes.push(0);
            labels[start] = label;
            stack.push(start);
            while let Some(i) = stack.pop() {
                sizes[label] += 1;
                let (x, y) = ((i % w) as i64, (i / w) as i64);
                for dy in -1i64..=1 {
                    for dx in -1i64..=1 {
                        if connectivity == Connectivity::Sides && dx != 0 && dy != 0 {
                            continue;
                        }
                        let (nx, ny) = (x + dx, y + dy);
                        if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                            continue;
                        }
                        let n = ny as usize * w + nx as usize;
                        if self.bits[n] && labels[n] == 0 {
                            labels[n] = label;
                            stack.push(n);
                        }
                    }
                }
            }
        }
        (labels, sizes)
    }

    pub fn nearest_feature(&self) -> NearestFeature {
        let (w, h) = (self.width, self.height);
        let none = usize::MAX;
        let mut column_nearest = vec![none; w * h];
        for x in 0..w {
            let mut last = none;
            for y in 0..h {
                if self.bits[y * w + x] {
                    last = y;
                }
                column_nearest[y * w + x] = last;
            }
            let mut next = none;
            for y in (0..h).rev() {
                if self.bits[y * w + x] {
                    next = y;
                }
                let current = column_nearest[y * w + x];
                let distance = |row: usize| if row == none { usize::MAX } else { row.abs_diff(y) };
                if distance(next) < distance(current) {
                    column_nearest[y * w + x] = next;
                }
            }
        }
        let mut distance = vec![f64::INFINITY; w * h];
        let mut index = vec![0usize; w * h];
        let mut sites: Vec<usize> = Vec::with_capacity(w);
        let mut bounds: Vec<f64> = Vec::with_capacity(w + 1);
        for y in 0..h {
            let height_at = |x: usize| {
                let row = column_nearest[y * w + x];
                (row != none).then(|| (row.abs_diff(y) as f64).powi(2))
            };
            sites.clear();
            bounds.clear();
            for x in 0..w {
                let Some(fx) = height_at(x) else { continue };
                loop {
                    let Some(&last) = sites.last() else {
                        sites.push(x);
                        bounds.push(f64::NEG_INFINITY);
                        break;
                    };
                    let fl = height_at(last).unwrap_or(f64::INFINITY);
                    let crossing = ((fx + (x * x) as f64) - (fl + (last * last) as f64)) / (2.0 * (x as f64 - last as f64));
                    if crossing <= *bounds.last().unwrap_or(&f64::NEG_INFINITY) {
                        sites.pop();
                        bounds.pop();
                        continue;
                    }
                    sites.push(x);
                    bounds.push(crossing);
                    break;
                }
            }
            if sites.is_empty() {
                continue;
            }
            let mut k = 0;
            for x in 0..w {
                while k + 1 < sites.len() && bounds[k + 1] < x as f64 {
                    k += 1;
                }
                let site = sites[k];
                let row = column_nearest[y * w + site];
                let dx = site.abs_diff(x) as f64;
                let dy = row.abs_diff(y) as f64;
                distance[y * w + x] = (dx * dx + dy * dy).sqrt();
                index[y * w + x] = row * w + site;
            }
        }
        NearestFeature { distance, index }
    }
}
