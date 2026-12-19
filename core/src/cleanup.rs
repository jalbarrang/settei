use crate::inpaint::inpaint_telea;
use crate::mask::{Connectivity, Mask};
use crate::picture::Rgba;

pub const SOLID_ALPHA: u8 = 128;
pub const UNDERPAINT_GROWTH: usize = 6;
const INPAINT_RADIUS: usize = 5;
const SPECK_MAX_PIXELS: usize = 60;
const SPECK_MAX_SHARE: f64 = 0.1;
const COPY_MIN_FRONT_ALPHA: u8 = 250;
const COPY_MAX_MEAN_DIFFERENCE: i32 = 10;
const COPY_MIN_PIXELS: usize = 200;
const COPY_SHAPE_CLOSING: usize = 3;
const OUTLINE_MAX_SATURATION: u8 = 76;
const OUTLINE_MAX_VALUE: u8 = 89;
const OUTLINE_OPENING: usize = 3;
const OUTLINE_SOFT_ALPHA: u8 = 200;
const OUTLINE_MAX_DISTANCE: f64 = 8.0;
const HOLE_SEARCH_DISTANCE: f64 = 20.0;
const HOLE_DISTANCE_COST: f64 = 3.0;
const PART_SHAPE_CLOSING: usize = 12;

pub type Layer = (String, Rgba);

pub fn solid(image: &Rgba) -> Mask {
    Mask::from_fn(image.width, image.height, |i| image.alpha(i) > SOLID_ALPHA)
}

pub fn painted(image: &Rgba) -> Mask {
    Mask::from_fn(image.width, image.height, |i| image.alpha(i) > 0)
}

pub fn owners(layers: &[Layer]) -> Vec<i32> {
    let n = layers.first().map(|(_, img)| img.pixel_count()).unwrap_or(0);
    let mut own = vec![-1i32; n];
    for (index, (_, image)) in layers.iter().enumerate() {
        for (i, o) in own.iter_mut().enumerate() {
            if image.alpha(i) > SOLID_ALPHA {
                *o = index as i32;
            }
        }
    }
    own
}

fn clear_pixels(image: &mut Rgba, which: &Mask) {
    for (i, pixel) in image.pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        if which.get(i) {
            pixel.fill(0);
        }
    }
}

fn copy_pixels(image: &mut Rgba, from: &Rgba, which: &Mask) {
    for i in 0..image.pixel_count() {
        if which.get(i) {
            image.pixels[i * 4..i * 4 + 4].copy_from_slice(&from.pixels[i * 4..i * 4 + 4]);
        }
    }
}

pub fn inpaint_into(image: &mut Rgba, target: &Mask, known: &Mask) {
    if !target.any() {
        return;
    }
    let mut rgb: Vec<u8> = image.pixels.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
    inpaint_telea(&mut rgb, image.width, image.height, &known.not().bits, INPAINT_RADIUS);
    for i in 0..image.pixel_count() {
        if target.get(i) {
            image.pixels[i * 4..i * 4 + 3].copy_from_slice(&rgb[i * 3..i * 3 + 3]);
            image.pixels[i * 4 + 3] = 255;
        }
    }
}

pub fn inpaint_rgb_preserving_alpha(image: &mut Rgba, target: &Mask, known: &Mask) {
    if !target.any() || !known.any() {
        return;
    }
    let mut rgb: Vec<u8> = image.pixels.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
    inpaint_telea(&mut rgb, image.width, image.height, &known.not().bits, INPAINT_RADIUS);
    for i in 0..image.pixel_count() {
        if target.get(i) {
            image.pixels[i * 4..i * 4 + 3].copy_from_slice(&rgb[i * 3..i * 3 + 3]);
        }
    }
}

pub fn drop_specks(layers: &mut [Layer]) {
    for (_, image) in layers.iter_mut() {
        let paint = painted(image);
        let (labels, sizes) = paint.components(Connectivity::SidesAndCorners);
        if sizes.len() < 3 {
            continue;
        }
        let total = paint.count() as f64;
        let small: Vec<bool> = sizes
            .iter()
            .enumerate()
            .map(|(label, &size)| label > 0 && size < SPECK_MAX_PIXELS && (size as f64) < SPECK_MAX_SHARE * total)
            .collect();
        let specks = Mask::from_fn(image.width, image.height, |i| small[labels[i]]);
        clear_pixels(image, &specks);
    }
}

fn mean_difference_below(a: &[u8], b: &[u8], limit: i32) -> bool {
    let total: i32 = (0..3).map(|c| (i32::from(a[c]) - i32::from(b[c])).abs()).sum();
    (f64::from(total) / 3.0) < f64::from(limit)
}

pub fn fix_copies(layers: &mut [Layer]) -> Vec<String> {
    let mut log = Vec::new();
    for index in 0..layers.len() {
        let (tag, image) = &layers[index];
        let mine = solid(image);
        let mut copy = Mask::new(image.width, image.height);
        for (front_tag, front) in &layers[index + 1..] {
            let same = Mask::from_fn(image.width, image.height, |i| {
                mine.get(i)
                    && front.alpha(i) > SOLID_ALPHA
                    && front.alpha(i) >= COPY_MIN_FRONT_ALPHA
                    && mean_difference_below(&image.pixels[i * 4..], &front.pixels[i * 4..], COPY_MAX_MEAN_DIFFERENCE)
            });
            let count = same.count();
            if count > COPY_MIN_PIXELS {
                copy = copy.or(&same);
                log.push(format!("{tag} repeated {front_tag} ({count} px)"));
            }
        }
        if !copy.any() {
            continue;
        }
        let own = mine.and_not(&copy);
        let shape = own.close(COPY_SHAPE_CLOSING).fill_holes();
        let image = &mut layers[index].1;
        inpaint_into(image, &copy.and(&shape), &own);
        clear_pixels(image, &copy.and_not(&shape));
    }
    log
}

fn saturation_and_value(rgb: &[u8]) -> (u8, u8) {
    let value = rgb[0].max(rgb[1]).max(rgb[2]);
    let lowest = rgb[0].min(rgb[1]).min(rgb[2]);
    if value == 0 {
        return (0, 0);
    }
    let divisor = (f64::from(255u32 << 12) / f64::from(value)).round() as u32;
    let saturation = (u32::from(value - lowest) * divisor + (1 << 11)) >> 12;
    (saturation.min(255) as u8, value)
}

pub fn give_outlines(source: &Rgba, layers: &mut [Layer], parts: &[String]) -> usize {
    let (width, height) = source.size();
    let alpha = painted(source);
    let line = Mask::from_fn(width, height, |i| {
        let (saturation, value) = saturation_and_value(&source.pixels[i * 4..i * 4 + 3]);
        alpha.get(i) && (saturation <= OUTLINE_MAX_SATURATION || value <= OUTLINE_MAX_VALUE)
    });
    let soft = Mask::from_fn(width, height, |i| alpha.get(i) && source.alpha(i) < OUTLINE_SOFT_ALPHA);
    let thin = line.and_not(&line.open(OUTLINE_OPENING)).or(&soft);
    let own = owners(layers);
    let coloured = Mask::from_fn(width, height, |i| alpha.get(i) && !thin.get(i) && own[i] >= 0);
    if !coloured.any() {
        return 0;
    }
    let nearest = coloured.nearest_feature();
    let is_part: Vec<bool> = layers.iter().map(|(tag, _)| parts.contains(tag)).collect();
    let part_of = |owner: i32| owner >= 0 && is_part[owner as usize];
    let new_owner: Vec<i32> = nearest.index.iter().map(|&j| own[j]).collect();
    let moving = Mask::from_fn(width, height, |i| {
        thin.get(i)
            && nearest.distance[i] <= OUTLINE_MAX_DISTANCE
            && new_owner[i] >= 0
            && new_owner[i] != own[i]
            && (part_of(new_owner[i]) || part_of(own[i]))
    });
    for index in 0..layers.len() {
        let take = Mask::from_fn(width, height, |i| moving.get(i) && new_owner[i] == index as i32);
        copy_pixels(&mut layers[index].1, source, &take);
        for (_, other) in layers[index + 1..].iter_mut() {
            clear_pixels(other, &take);
        }
    }
    moving.count()
}

pub fn fill_holes(source: &Rgba, layers: &mut [Layer]) -> usize {
    fill_holes_outside(source, layers, &Mask::new(source.width, source.height))
}

pub fn fill_holes_outside(source: &Rgba, layers: &mut [Layer], covered: &Mask) -> usize {
    let (width, height) = source.size();
    let own = owners(layers);
    let holes = Mask::from_fn(width, height, |i| source.alpha(i) > SOLID_ALPHA && own[i] < 0 && !covered.get(i));
    if !holes.any() {
        return 0;
    }
    let rgb = |i: usize| [f32::from(source.pixels[i * 4]), f32::from(source.pixels[i * 4 + 1]), f32::from(source.pixels[i * 4 + 2])];
    let mut best = vec![f32::INFINITY; width * height];
    let mut pick = vec![-1i32; width * height];
    for index in 0..layers.len() {
        let visible = Mask::from_fn(width, height, |i| own[i] == index as i32);
        if !visible.any() {
            continue;
        }
        let nearest = visible.nearest_feature();
        for i in 0..width * height {
            if !holes.get(i) || nearest.distance[i] > HOLE_SEARCH_DISTANCE {
                continue;
            }
            let (here, there) = (rgb(i), rgb(nearest.index[i]));
            let colour = ((here[0] - there[0]).abs() + (here[1] - there[1]).abs() + (here[2] - there[2]).abs()) / 3.0;
            let score = f64::from(colour) + HOLE_DISTANCE_COST * nearest.distance[i];
            if score < f64::from(best[i]) {
                best[i] = score as f32;
                pick[i] = index as i32;
            }
        }
    }
    let owned = Mask::from_fn(width, height, |i| own[i] >= 0);
    if owned.any() {
        let nearest = owned.nearest_feature();
        for i in 0..width * height {
            if holes.get(i) && pick[i] < 0 {
                pick[i] = own[nearest.index[i]];
            }
        }
    }
    for (index, (_, image)) in layers.iter_mut().enumerate() {
        let take = Mask::from_fn(width, height, |i| holes.get(i) && pick[i] == index as i32);
        copy_pixels(image, source, &take);
    }
    holes.count()
}

pub fn underpaint(layers: &mut [Layer], changed: &[(String, Mask)]) {
    let Some((_, first)) = layers.first() else { return };
    let (width, height) = first.size();
    let mut front = Mask::new(width, height);
    let mut covers = Vec::with_capacity(layers.len());
    for (_, image) in layers.iter().rev() {
        covers.push(front.clone());
        front = front.or(&solid(image));
    }
    covers.reverse();
    let names: Vec<String> = layers.iter().map(|(tag, _)| tag.clone()).collect();
    for index in 0..layers.len() {
        let own = solid(&layers[index].1);
        let mut grow = own.dilate(UNDERPAINT_GROWTH).and(&covers[index]).and_not(&own);
        for (name, part) in changed {
            let in_front = names.iter().position(|n| n == name).is_some_and(|p| p > index);
            if *name == names[index] || !in_front {
                continue;
            }
            let far_part = part.and_not(&own.dilate(PART_SHAPE_CLOSING));
            let shape = own.or(part).close(PART_SHAPE_CLOSING).and_not(&far_part).fill_holes();
            grow = grow.or(&shape.and(part).and_not(&own));
        }
        inpaint_into(&mut layers[index].1, &grow, &own);
    }
}
